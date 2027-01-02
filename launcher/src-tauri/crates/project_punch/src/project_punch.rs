//! The training pack behind Home's lab button: Project+ Training Mode Mod (P+TMM,
//! https://github.com/skierrz/pplus-training-mode, GPL-3.0, by skierrz), a Syriinge plugin for
//! Project+ with a boot menu of drills and scenarios, the Training Lab, and a Replay Vault that plays
//! Brawl Online's .brep replays with takeover (take a player over at any moment, retry it, save and
//! load states). Offline only. It replaced Project Punch (Wisp's plugin): a card made by an older
//! launcher is updated in place, Project Punch's files deleted from it (docs/design/training-mode.md).
//!
//! It cannot run beside our online plugin (both load into P+'s Syringe heap) and it acts in Versus
//! matches, so it gets an SD card of its own, made once and kept: `<netplay>/project-punch/sd.raw`
//! (the folder keeps its old name), a copy of P+'s plain card with the release's `Project+/` files
//! written on it, booted with P+'s Offline Launcher. TMM boots to Training itself (holding X or Y
//! picks Versus), so the BootToCSS patch older launchers made is undone there; Gecko codes give
//! Training to the first port with a controller, and to any port that presses a button on its
//! character select (MENU_PAD_CODES). The build is the one the games catalog pins (`training`), or
//! this launcher's own (default_release) when the catalog pins none: a new build needs no launcher
//! release. An update rewrites only the pack's files on the kept card; a new P+ release makes the
//! card again. Removing it deletes the folder.
//!
//! "Practice in Training" (a replay's button): card_for_play writes the replay into
//! `/Project+/replays/` and its path into `/Project+/replays/autoplay.txt`, which TMM's boot menu
//! reads to play it at once (auto-play, in the build we pin). The replay viewer's "Play from here" also
//! writes `/Project+/replays/autoplay-at.txt`: the frame to stop at, and the player to play on as.

use crate::error::{io, PpError, PpResult};
use crate::types::*;
use crate::without_pauses::without_pauses;
use futures::future::BoxFuture;
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_common::copy_file::{copy_file_with_progress, CopyOptions};
use ppo_common::download::{FetchResponse, Transport};
use ppo_common::fetch_error::{fetch_error_message, fetch_retrying, JsError, NO_ANSWER_RETRY_MS};
use ppo_common::node_error::NodeError;
use ppo_common::{js, node_path};
use ppo_dolphin_install::disk_space::{as_disk_space_error, ensure_free_space};
use ppo_dolphin_install::paths::PLUGIN_SD_PATH;
use ppo_dolphin_install::pplus_builds::pplus_build_name;
use ppo_dolphin_install::stream_zip::StreamZip;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const PROJECT_PUNCH_FOLDER: &str = "project-punch";
/// The manifest's `pack` for P+TMM; a manifest without it is Project Punch's (an older launcher's card).
pub const TRAINING_PACK: &str = "tmm";

/// The build this launcher plays when the catalog pins none: P+TMM v1.0.1-pre4's SD card files.
const DEFAULT_VERSION: &str = "v1.0.1-pre4";
const DEFAULT_URL: &str = "https://github.com/skierrz/pplus-training-mode/releases/download/v1.0.1-pre4/TrainingMode-1.0.1-pre4-SD-card-files.zip";
const DEFAULT_SIZE: f64 = 1_011_087.0;
const DEFAULT_SHA256: &str = "f63692268ce043c4fe51ebb289e04520285eaa797adffc554e226cdce183a104";

/// Where TMM lists replays, and the auto-play request.
pub const REPLAYS_DIR: &str = "/Project+/replays";
pub const AUTOPLAY_PATH: &str = "/Project+/replays/autoplay.txt";
/// Where that replay stops for the player to play on: "<frame from its first> <port 1-4>\n"; empty:
/// it plays from its start. An older pack doesn't read it, and plays from the start.
pub const AUTOPLAY_AT_PATH: &str = "/Project+/replays/autoplay-at.txt";
/// Where a practiced replay stops, and as whom the player plays on (the page's `start`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PracticeStart {
    /// From the replay's first.
    pub frame: u32,
    /// 1-4.
    pub port: u8,
}

impl PracticeStart {
    /// `{ frame, port }`; None for anything else.
    pub fn from_value(value: &Value) -> Option<Self> {
        let whole = |key: &str| value.get(key)?.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= f64::from(u32::MAX));
        let (frame, port) = (whole("frame")?, whole("port")?);
        (1.0..=4.0).contains(&port).then_some(Self { frame: frame as u32, port: port as u8 })
    }
}

/// Its presence turns our TMM build's Replays into the list of the replays the launcher puts on the card
/// (our fork, `src/menu/autoplay.h`): opened at once, newest first, players' names and dates, no Vault.
pub const LIST_MARKER_PATH: &str = "/Project+/replays/brawlonline.txt";
/// The replays the launcher keeps on the card for that list: the player's newest Project+ replays of the
/// card's release, at most this many and bytes, and what the card keeps free for the game's own files
/// (Training Mode's settings and recordings, P+'s): the newest that fit in the rest.
pub const RECENT_KEPT: usize = 40;
const RECENT_BYTES: u64 = 96 * 1024 * 1024;
pub const CARD_RESERVE: u64 = 8 * 1024 * 1024;
/// The card files the launcher wrote there (`<folder>/replays.json`): the ones it may delete again.
const SYNCED_NAME: &str = "replays.json";
/// Beside it (`<folder>/replay-sizes.json`): each card file's size here and there. A replay with a pause in it goes onto the
/// card without the pause (`without_pauses`), so its size there says nothing by itself.
const SIZES_NAME: &str = "replay-sizes.json";
const MAX_REPLAY: u64 = 16 * 1024 * 1024;

const CARD_NAME: &str = "sd.raw";
const MANIFEST_NAME: &str = "manifest.json";
const MAX_ZIP: f64 = 16.0 * 1024.0 * 1024.0;
const MAX_FILES: usize = 200;
const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const CARD_SYNC_BYTES: u64 = 64 * 1024 * 1024;
const USER_AGENT: &str = "BrawlOnline-Launcher";
/// What the pack is called in its messages.
const NAME: &str = "Training Mode";

/// P+'s codesets that hold BootToCSS: the Offline Launcher's (booted here) and the Netplay Launcher's.
pub const BOOT_CODESETS: [&str; 2] = ["/Project+/BOOST.GCT", "/Project+/NETBOOST.GCT"];

// BootToCSS v5.4's last port check and its default case, as assembled into the codeset: blt
// LOOP_START; addi r4,r21,0x1B54 ("sqVsMelee"); li r5,0; b %END%; then the Start case.
const BOOT_DEFAULT_CASE: [u32; 6] = [0x41a0ff84, 0x38951b54, 0x38a00000, 0x48000038, 0x38951c94, 0x38a00014];
// addi r4,r21,0x1870: "sqTraining" (the code's loadTraining), what L/R at boot picks.
const BOOT_TRAINING: u32 = 0x38951870;

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// Where BootToCSS's default case is in `data` (a codeset), booting to Versus or (patched) Training.
fn boot_default_case(data: &[u8]) -> Option<usize> {
    (0..=data.len().checked_sub(BOOT_DEFAULT_CASE.len() * 4)?).step_by(4).find(|&off| {
        BOOT_DEFAULT_CASE.iter().enumerate().all(|(i, w)| {
            let v = word(data, off + i * 4);
            v == *w || (i == 1 && v == BOOT_TRAINING)
        })
    })
}

fn with_boot(data: &[u8], name: u32) -> Option<Vec<u8>> {
    let off = boot_default_case(data)?;
    let mut out = data.to_vec();
    out[off + 4..off + 8].copy_from_slice(&name.to_be_bytes());
    Some(out)
}

/// `data` (a codeset) with BootToCSS's default case booting to Training instead of Versus, or None
/// when the code is not there. A codeset patched already is found too. What launchers did for
/// Project Punch; P+TMM's cards are restored (restore_boot_to_versus).
pub fn patch_boot_to_training(data: &[u8]) -> Option<Vec<u8>> {
    with_boot(data, BOOT_TRAINING)
}

/// `data` (a codeset) with BootToCSS's default case booting to Versus, as P+ has it, where an older
/// launcher pointed it at Training: TMM picks Training at boot itself, only where P+ picks Versus
/// (and leaves Versus to a held X or Y). None when the code is not there.
pub fn restore_boot_to_versus(data: &[u8]) -> Option<Vec<u8>> {
    with_boot(data, BOOT_DEFAULT_CASE[1])
}

// The controller that plays Training (bug report #613): Gecko codes, run each frame from the
// codeset, give the menu decision pad to the first GameCube port with a controller while the
// decision pad's own port has none (gfPadStatus at 0x805BAD00 + 0x40 * port, +0x38 0xFF: no
// controller). `first_port_codes` writes the codes, for the first `pads` system pads.
//
// Wii controllers (bug report #749, KURO#805, launcher 0.2.49: a controller set up as a Wii Remote's
// Classic Controller, port 1 None, did nothing in Training, while set up as a GameCube controller it
// played): the system pads are 8, GameCube ports 0-3 and Wii Remotes 0-3 in pads 4-7, and the
// select reads a Wii Remote's pad as Versus does (its port 4-7, the match's controller pad + 1). The
// codes before covered pads 0-3 only (`LEGACY_PADS`); they now cover all 8. A GameCube port still
// comes first: the lowest pad is written last.
const PAD_ERROR: u32 = 0x805bad38;
const SYSTEM_PADS: u32 = 8;
const LEGACY_PADS: u32 = 4;

fn first_port_codes(pads: u32) -> Vec<u32> {
    let mut words: Vec<u32> = Vec::new();
    let at = |port: u32| (PAD_ERROR + 0x40 * port) & 0x01ff_ffff;
    // The decision pad starts on a GameCube port (0 at boot); one a Wii Remote took keeps it.
    for d in 0..4u32 {
        words.extend([0x48000000, 0x805a00e0, 0xde000000, 0x80009400, 0x58010000, 0x1c, 0xde000000, 0x80009400]);
        words.extend([0x30000024, d, 0x28000000 | at(d), 0x00ffff00]);
        for n in (0..pads).rev() {
            if n != d {
                words.extend([0x2a000000 | at(n), 0x00ffff00, 0x14000024, n, 0xe2000001, 0]);
            }
        }
        words.extend([0xe0000000, 0x80008000]);
    }
    words
}

// Any port takes Training's character select by pressing a button there (bug report #727, GEMZ#93,
// launcher 0.2.48: a Steam Controller on port 1 kept Training, and the GameCube controller in the
// adapter's port 4 never moved the hand). The codes above leave the select to port 1 while port 1
// has a controller, idle or not. The select's player (muSelCharPlayerArea 0, scSelctCharacter +0x400
// -> muSelCharTask, +0x44) reads the port in its +0x1DC, which it takes from the decision pad when
// it opens and which goes on to the match (gmPlayerInitData's controller); written there, the hand
// follows the new port from the next frame. So, on the character select of sqTraining only (the
// scene manager's sequence and scene names), the first port holding a button (gfPadStatus +0x2: what
// the system pads keep of the buttons, 0xE080 not buttons; a Wii Remote's pad is in the game's bits
// too) gets area 0 and the decision pad, which a later visit opens with. `take_over_codes` writes the
// codes, for the first `pads` system pads.
//
// The name tag list follows too (bug report #933, FAGN#640, launcher 0.2.64, EmissaryRecomp on a
// Steam Deck: a GameCube controller in an adapter, P2 behind the Deck's own controls, moved the hand,
// but the tag list took only the Deck's buttons until a tag was picked). The area keeps a second copy
// of its port: its key repeat at +0x4, whose +0x4 byte is the mask of the pads it reads (1 << port;
// fn_800B9804 sets it, and the tag list takes its moves and its A from the repeat). Online's CSS had
// the same gap (bug report #665, online_menu.cpp followUsedPad, which calls fn_800B9804). Gecko writes
// the mask alone: these codes run every frame the button is held, and fn_800B9804 also zeroes the
// repeat's timers, which would stop a held direction from repeating.
const PAD_BUTTONS: u32 = 0x805bad02;
const IS_POINTER: [u32; 2] = [0xde000000, 0x80009400];
const REPEAT_PADS: u32 = 0x8;

fn take_over_codes(pads: u32, repeat: bool) -> Vec<u32> {
    // A pointer check is an if of its own: in a port's branch, which one endif closes, the pointers
    // checked before are loaded again without one.
    let load = |offset: u32, check: bool| {
        let mut w = vec![0x58010000, offset];
        if check {
            w.extend(IS_POINTER);
        }
        w
    };
    let scene_manager = |check: bool| {
        let mut w = vec![0x48000000, 0x805a0060];
        if check {
            w.extend(IS_POINTER);
        }
        w
    };
    let area = |check: bool| [scene_manager(check), load(0x4, check), load(0x400, check), load(0x44, check)].concat();
    let mut words = [scene_manager(true), load(0x10, true), load(0, true), vec![0x30000000, 0x73715472, 0x30000004, 0x61696e69]].concat();
    words.extend([scene_manager(true), load(0x4, true), load(0, true), vec![0x30000000, 0x73635365, 0x30000004, 0x6c637443]].concat());
    words.extend(area(true));
    for n in (0..pads).rev() {
        let at = (PAD_BUTTONS + 0x40 * n) & 0x01ff_ffff;
        words.extend([0x2a000000 | at, 0xe0800000, 0x140001dc, n]);
        if repeat {
            words.extend([0x10000000 | REPEAT_PADS, 1 << n]);
        }
        words.extend([vec![0x48000000, 0x805a00e0], load(0x1c, false), vec![0x14000024, n], area(false), vec![0xe2000001, 0]].concat());
    }
    words.extend([0xe0000000, 0x80008000]);
    words
}

fn to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// The Training controller codes (MENU_PAD_CODES).
pub fn menu_pad_codes_bytes() -> &'static [u8] {
    static CODES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    CODES.get_or_init(|| to_bytes(&[first_port_codes(SYSTEM_PADS), take_over_codes(SYSTEM_PADS, true)].concat()))
}

/// What older launchers put before the codeset's end, newest first (from bug report #749 until #933:
/// the take-over without the tag list's pad; from #727 until #749: the take-over, GameCube ports only;
/// from #613 until #727: the first port only): OLDER_MENU_PAD_CODES.
pub fn older_menu_pad_codes() -> &'static [Vec<u8>] {
    static CODES: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    CODES.get_or_init(|| {
        vec![
            to_bytes(&[first_port_codes(SYSTEM_PADS), take_over_codes(SYSTEM_PADS, false)].concat()),
            to_bytes(&[first_port_codes(LEGACY_PADS), take_over_codes(LEGACY_PADS, false)].concat()),
            to_bytes(&first_port_codes(LEGACY_PADS)),
        ]
    })
}

const GCT_END: [u8; 8] = [0xf0, 0, 0, 0, 0, 0, 0, 0];
/// The Offline Launcher reads BOOST.GCT to 0x80550010; P+'s codesets end below 0x80560000.
pub const MAX_BOOST_CODESET: usize = 0x80560000 - 0x80550010;

fn includes(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// `data` (a codeset) with MENU_PAD_CODES before its end, in place of an older launcher's codes
/// there; the same `data` when they are there already; None when it does not end as a codeset does
/// or would grow past MAX_BOOST_CODESET.
pub fn add_menu_pad_codes(data: &[u8]) -> Option<Vec<u8>> {
    let codes = menu_pad_codes_bytes();
    if includes(data, codes) {
        return Some(data.to_vec());
    }
    if data.len() < 16 || data.len() % 8 != 0 || data[data.len() - 8..] != GCT_END {
        return None;
    }
    let mut body = &data[..data.len() - 8];
    if let Some(older) = older_menu_pad_codes().iter().find(|c| body.len() >= c.len() && body[body.len() - c.len()..] == c[..]) {
        body = &body[..body.len() - older.len()];
    }
    if body.len() + codes.len() + GCT_END.len() > MAX_BOOST_CODESET {
        return None;
    }
    let mut out = body.to_vec();
    out.extend_from_slice(codes);
    out.extend_from_slice(&GCT_END);
    Some(out)
}

/// `/^[\w.+-]{1,40}$/` (its length in UTF-16 units; the characters are ASCII).
fn is_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 40 && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

/// A pinned build (the catalog's `training`): its version (`/^[\w.+-]{1,40}$/`), an http(s) zip of at
/// most 16 MiB (http as the games' files: a local store; the sha256 checks it) and its sha256 (64
/// lowercase hex digits). None when any of it is wrong.
pub fn pinned_release(version: &str, url: &str, size: f64, sha256: &str) -> Option<ProjectPunchRelease> {
    let ok = is_tag(version)
        && (url.starts_with("https://") || url.starts_with("http://"))
        && size > 0.0
        && size <= MAX_ZIP
        && size.fract() == 0.0
        && sha256.len() == 64
        && sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !ok {
        return None;
    }
    let asset_name = url.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("training.zip").to_owned();
    Some(ProjectPunchRelease { version: version.to_owned(), asset_name, url: url.to_owned(), size, sha256: Some(sha256.to_owned()) })
}

/// The build this launcher plays when the catalog pins none.
pub fn default_release() -> ProjectPunchRelease {
    pinned_release(DEFAULT_VERSION, DEFAULT_URL, DEFAULT_SIZE, DEFAULT_SHA256).expect("the built-in pin is valid")
}

/// The SD name of a replay Practice writes: its file name, letters, digits, `-`, `_` and `.` only, at
/// most 64 characters, ending in `.brep`. None for anything else.
pub fn practice_name(local: &str) -> Option<String> {
    let base = node_path::basename(&local.replace('\\', "/"));
    let stem = base.len().checked_sub(5).filter(|&n| base[n..].eq_ignore_ascii_case(".brep")).map(|n| &base[..n])?;
    let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).take(59).collect();
    let clean = clean.trim_start_matches('.');
    (!clean.is_empty() && clean != "autoplay").then(|| format!("{clean}.brep"))
}

/// The Project+ release a .brep was recorded on (its INFO's `build.pplus`), when it is Project+'s own
/// (`build.gameBuild` "Project+:..."); None for a mod's replay, another format or an unreadable file.
pub fn replay_pplus_release(path: &str) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 32];
    f.read_exact(&mut head).ok()?;
    if head[..8] != [0x89, b'B', b'R', b'P', 0x0D, 0x0A, 0x1A, 0x0A] {
        return None;
    }
    let hdr = u32::from_le_bytes(head[12..16].try_into().ok()?) as usize;
    if !(32..=256).contains(&hdr) {
        return None;
    }
    let mut rest = vec![0u8; hdr - 32 + 20];
    f.read_exact(&mut rest).ok()?;
    let ch = &rest[hdr - 32..];
    let flags = u32::from_le_bytes(ch[4..8].try_into().ok()?);
    let stored = u32::from_le_bytes(ch[8..12].try_into().ok()?) as usize;
    if &ch[..4] != b"INFO" || stored == 0 || stored > 64 * 1024 {
        return None;
    }
    let mut payload = vec![0u8; stored];
    f.read_exact(&mut payload).ok()?;
    let raw = if flags & 1 != 0 {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(&payload[..]).take(256 * 1024).read_to_end(&mut out).ok()?;
        out
    } else {
        payload
    };
    let info: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let build = info.get("build")?;
    build.get("gameBuild")?.as_str()?.starts_with("Project+:").then_some(())?;
    Some(build.get("pplus")?.as_str()?.to_owned())
}

/// The player's newest Project+ replays of `release` in the replay folders (each folder's own .brep files
/// and those of its month folders, `YYYY-MM`, where the launcher saves games): newest first by their
/// time, at most `kept` of them and `bytes` together. (path, size).
pub fn recent_replays(folders: &[String], release: &str, kept: usize, bytes: u64) -> Vec<(String, u64)> {
    let is_month = |n: &str| n.len() == 7 && n.as_bytes()[4] == b'-' && n.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit());
    let mut found: Vec<(std::time::SystemTime, String, u64)> = Vec::new();
    let add_dir = |dir: &std::path::Path, found: &mut Vec<(std::time::SystemTime, String, u64)>, months: bool| {
        let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut subs = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                if months && is_month(&name) {
                    subs.push(e.path());
                }
            } else if name.len() > 5 && name[name.len() - 5..].eq_ignore_ascii_case(".brep") && md.len() > 0 && md.len() <= MAX_REPLAY {
                found.push((md.modified().unwrap_or(std::time::UNIX_EPOCH), e.path().to_string_lossy().to_string(), md.len()));
            }
        }
        subs
    };
    for folder in folders.iter().filter(|f| !f.is_empty()) {
        for sub in add_dir(std::path::Path::new(folder), &mut found, true) {
            add_dir(&sub, &mut found, false);
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = Vec::new();
    let mut total = 0u64;
    for (_, path, size) in found {
        if out.len() >= kept || total + size > bytes {
            break;
        }
        if replay_pplus_release(&path).as_deref() == Some(release) {
            total += size;
            out.push((path, size));
        }
    }
    out
}

/// The SD path of a zip entry under its `Project+/` folder (`/Project+/...`), or None for anything else.
pub fn card_path_of(entry_name: &str) -> Option<String> {
    let name = entry_name.replace('\\', "/");
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let at = parts.iter().position(|p| p.to_lowercase() == "project+")?;
    if at == parts.len() - 1 || parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return None;
    }
    let mut out = vec!["Project+"];
    out.extend_from_slice(&parts[at + 1..]);
    Some(format!("/{}", out.join("/")))
}

/// The clone hook of copyFileWithProgress (tests).
pub type CloneHook = Arc<dyn Fn(String, String) -> BoxFuture<'static, Result<(), NodeError>> + Send + Sync>;

/// What a `ProjectPunch` store is made with.
#[derive(Clone)]
pub struct ProjectPunchOptions {
    /// `<netplay>/project-punch`.
    pub root: String,
    /// P+'s plain card (`<netplay User>/Wii/sd.raw`): only read.
    pub source_card: Arc<dyn Fn() -> String + Send + Sync>,
    /// The P+ release the launcher plays (the card is made again when it changes).
    pub pplus_release: Arc<dyn Fn() -> String + Send + Sync>,
    /// The release the card is on, when it is not `release` (P+'s build fingerprints), else None.
    pub other_pplus_build: Arc<dyn Fn(String, String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    /// The build the games catalog pins (`training`), None when it pins none (default_release then).
    pub pinned: Arc<dyn Fn() -> BoxFuture<'static, Option<ProjectPunchRelease>> + Send + Sync>,
    /// The replay folders (the root and the extra ones): the newest Project+ replays go on the card.
    pub replay_folders: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    /// `None`: Node's fetch.
    pub fetch: Option<Arc<dyn Transport + Send + Sync>>,
    pub log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_change: Option<Arc<dyn Fn(ProjectPunchState) + Send + Sync>>,
    pub clone: Option<CloneHook>,
}

#[derive(Clone, Default)]
struct Abort {
    aborted: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl Abort {
    fn abort(&self) {
        self.aborted.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
    fn aborted(&self) -> bool {
        self.aborted.load(Ordering::SeqCst)
    }
    async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            if self.aborted() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Default)]
struct St {
    release: Option<ProjectPunchRelease>,
    release_at: f64,
    release_error: Option<String>,
    job: Option<ProjectPunchJob>,
    abort: Option<Abort>,
    last_error: Option<String>,
    running: bool,
    last_report: f64,
}

struct Inner {
    opts: ProjectPunchOptions,
    lock: tokio::sync::Mutex<()>,
    st: Mutex<St>,
}

type Written = Vec<(String, Vec<u8>)>;

#[derive(Clone)]
pub struct ProjectPunch(Arc<Inner>);

/// Node's `fetch` through ppo-common.
struct NodeTransport;

impl Transport for NodeTransport {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        ppo_common::node_fetch::NodeFetch.fetch(url, headers)
    }
}

async fn read_body(res: FetchResponse, abort: Option<&Abort>, mut on_piece: impl FnMut(usize) -> PpResult<()>) -> Result<Vec<u8>, BodyError> {
    let mut all = Vec::new();
    if let Some(mut body) = res.body {
        loop {
            let piece = match abort {
                Some(a) => tokio::select! {
                    biased;
                    () = a.wait() => return Err(BodyError::Aborted),
                    p = body.chunk() => p,
                },
                None => body.chunk().await,
            };
            match piece {
                Ok(Some(p)) => {
                    all.extend_from_slice(&p);
                    on_piece(p.len()).map_err(BodyError::Punch)?;
                }
                Ok(None) => break,
                Err(e) => return Err(BodyError::Js(e)),
            }
        }
    }
    Ok(all)
}

enum BodyError {
    Aborted,
    Js(JsError),
    Punch(PpError),
}

impl ProjectPunch {
    pub fn new(opts: ProjectPunchOptions) -> Self {
        ProjectPunch(Arc::new(Inner { opts, lock: tokio::sync::Mutex::new(()), st: Mutex::new(St::default()) }))
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.0.st.lock().unwrap()
    }

    fn log(&self, message: String) {
        if let Some(log) = &self.0.opts.log {
            log(message);
        }
    }

    fn transport(&self) -> Arc<dyn Transport + Send + Sync> {
        self.0.opts.fetch.clone().unwrap_or_else(|| Arc::new(NodeTransport))
    }

    pub fn root(&self) -> &str {
        &self.0.opts.root
    }

    pub fn card_image(&self) -> String {
        node_path::join(&[&self.0.opts.root, CARD_NAME])
    }

    fn manifest_file(&self) -> String {
        node_path::join(&[&self.0.opts.root, MANIFEST_NAME])
    }

    /// Its Dolphin is open (or closed): the card is neither updated nor removed meanwhile.
    pub fn set_running(&self, running: bool) {
        self.st().running = running;
        self.emit_later();
    }

    /// Whether Training Mode's game is open.
    pub fn running(&self) -> bool {
        self.st().running
    }

    async fn read_manifest(&self) -> Option<Value> {
        let text = tokio::fs::read(self.manifest_file()).await.ok()?;
        let m: Value = serde_json::from_slice(&text).ok()?;
        (m.get("v").and_then(Value::as_f64) == Some(1.0) && m.get("version").is_some_and(Value::is_string) && m.get("files").is_some_and(Value::is_array)).then_some(m)
    }

    async fn emit(&self) {
        if let Some(on_change) = self.0.opts.on_change.clone() {
            on_change(self.state(false).await);
        }
    }

    fn emit_later(&self) {
        let me = self.clone();
        tokio::spawn(async move { me.emit().await });
    }

    /// The build to install: the catalog's pin, else this launcher's own (always one).
    pub async fn latest(&self, _refresh: bool) -> Option<ProjectPunchRelease> {
        let release = (self.0.opts.pinned)().await.unwrap_or_else(default_release);
        let mut st = self.st();
        st.release = Some(release.clone());
        st.release_at = js::date_now();
        st.release_error = None;
        Some(release)
    }

    pub async fn state(&self, refresh: bool) -> ProjectPunchState {
        if refresh || self.st().release.is_none() {
            self.latest(true).await;
        }
        let manifest = self.read_manifest().await;
        let card_bytes = ppo_common::fs_stat::metadata_async(self.card_image()).await.map_or(0.0, |m| m.len() as f64);
        let source_bytes = ppo_common::fs_stat::metadata_async((self.0.opts.source_card)()).await.map_or(0.0, |m| m.len() as f64);
        let installed = manifest.filter(|_| card_bytes > 0.0);
        let pplus = (self.0.opts.pplus_release)();
        let needs_card = match &installed {
            None => true,
            Some(m) => m.get("pplusRelease").and_then(Value::as_str) != Some(pplus.as_str()) || card_bytes != source_bytes,
        };
        let st = self.st();
        let latest = st.release.clone();
        let version = installed.as_ref().and_then(|m| m["version"].as_str().map(str::to_owned));
        // Project Punch's card (no `pack`) is never up to date: the update makes it P+TMM's.
        let is_tmm = installed.as_ref().is_some_and(|m| m.get("pack").and_then(Value::as_str) == Some(TRAINING_PACK));
        let up_to_date = is_tmm && !needs_card && latest.as_ref().is_none_or(|l| Some(&l.version) == version.as_ref());
        ProjectPunchState {
            folder: self.0.opts.root.clone(),
            card_path: self.card_image(),
            installed: installed.map(|m| ProjectPunchInstalled {
                version: version.clone().unwrap_or_default(),
                pack: m.get("pack").cloned().unwrap_or(Value::Null),
                card_bytes,
                pplus_release: m.get("pplusRelease").cloned().unwrap_or(Value::Null),
                boots_to_training: m.get("bootsToTraining").cloned().unwrap_or(Value::Null),
                installed_at: m.get("installedAt").cloned().unwrap_or(Value::Null),
            }),
            latest_error: if latest.is_some() { None } else { st.release_error.clone() },
            download_bytes: if up_to_date { 0.0 } else { latest.as_ref().map_or(0.0, |l| l.size) },
            latest,
            needs_card,
            up_to_date,
            job: st.job.clone(),
            running: st.running,
            error: st.last_error.clone(),
        }
    }

    /// Before a play (the lab button's Play, Practice in Training): a card behind the build the catalog
    /// pins (or still Project Punch's, or from another Project+ release) is updated first, as Update
    /// would, so a play never boots an older build. False when that update was cancelled. When it fails
    /// and the card there still plays (the site can't be reached, say), that card plays.
    pub async fn update_for_play(&self) -> PpResult<bool> {
        let s = self.state(true).await;
        let (Some(installed), Some(latest)) = (&s.installed, &s.latest) else {
            return Ok(true);
        };
        if s.up_to_date || s.running || s.job.is_some() {
            return Ok(true);
        }
        self.log(format!("{NAME}: updating {} to {} before playing", installed.version, latest.version));
        match self.install().await {
            Ok(_) => Ok(true),
            Err(err) if err.is_cancelled() => Ok(false),
            Err(err) => {
                let after = self.state(false).await;
                let plays = !after.needs_card && after.installed.as_ref().is_some_and(|i| i.pack.as_str() == Some(TRAINING_PACK));
                if !plays {
                    return Err(err);
                }
                self.log(format!("{NAME}: its update failed, playing {} ({})", after.installed.map(|i| i.version).unwrap_or_default(), err.message));
                Ok(true)
            }
        }
    }

    /// The card to boot, or an error when there is none, it must be made again first, or it is still
    /// Project Punch's. Its codesets are brought up to date first (patch_codesets). With `practice` (a
    /// .brep on this computer), the replay goes into TMM's replays folder and auto-play's request
    /// names it; without, the request is emptied (one a game never took would play otherwise). `start`:
    /// where in it to play on, as whom ([`AUTOPLAY_AT_PATH`]).
    pub async fn card_for_play(&self, practice: Option<String>, start: Option<PracticeStart>) -> PpResult<String> {
        let s = self.state(false).await;
        let Some(installed) = &s.installed else {
            return Err(PpError::punch(format!("{NAME} is not downloaded.")));
        };
        if s.needs_card {
            return Err(PpError::punch(format!("{NAME}'s SD card is from another Project+ version. Update it first.")));
        }
        if installed.pack.as_str() != Some(TRAINING_PACK) {
            return Err(PpError::punch(format!("{NAME} replaces Project Punch. Update it first.")));
        }
        if self.st().job.is_some() {
            return Err(PpError::punch(format!("{NAME} is being updated.")));
        }
        let practiced = match &practice {
            Some(local) => {
                let name = practice_name(local).ok_or_else(|| PpError::punch("That replay can't be practiced (not a .brep file)."))?;
                let size = ppo_common::fs_stat::metadata_async(local).await.map_err(|e| io(&e, "stat", local))?.len();
                if size == 0 || size > MAX_REPLAY {
                    return Err(PpError::punch("That replay can't be practiced (its file is empty or too large)."));
                }
                Some((format!("{REPLAYS_DIR}/{name}"), local.clone()))
            }
            None => None,
        };
        if self.st().running {
            return Err(PpError::punch(format!("{NAME}'s game is open already.")));
        }
        let _lock = self.0.lock.lock().await;
        // TMM's list: the practiced replay, then the player's newest of this card's release.
        let folders = (self.0.opts.replay_folders)();
        let release = installed.pplus_release.as_str().unwrap_or_default().to_owned();
        let recent = tokio::task::spawn_blocking(move || recent_replays(&folders, &release, RECENT_KEPT, RECENT_BYTES)).await.unwrap_or_default();
        let mut wanted: Vec<(String, String)> = practiced.iter().cloned().collect();
        for (local, _) in recent {
            if let Some(name) = practice_name(&local) {
                let sd = format!("{REPLAYS_DIR}/{name}");
                if !wanted.iter().any(|(p, _)| p.eq_ignore_ascii_case(&sd)) {
                    wanted.push((sd, local));
                }
            }
        }
        let synced_file = node_path::join(&[&self.0.opts.root, SYNCED_NAME]);
        let synced: Vec<String> = tokio::fs::read(&synced_file).await.ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let request = practiced.as_ref().map(|(p, _)| format!("{p}\n")).unwrap_or_default();
        let start = practiced.as_ref().and_then(|(_, local)| Some((start?, local.clone())));
        let sizes_file = node_path::join(&[&self.0.opts.root, SIZES_NAME]);
        let mut sizes: BTreeMap<String, (u64, u64)> = tokio::fs::read(&sizes_file).await.ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let must = practiced.as_ref().map(|(p, _)| p.clone());
        let (names, logs, on_card, sizes) = change_card(self.card_image(), move |vol| {
            let (mut written, _, mut logs) = patch_codesets(vol)?;
            // (The frame counted as in the copy on the card.)
            let start = start.map(|(s, local)| {
                let frame = std::fs::read(&local).ok().and_then(|data| without_pauses(&data)).map_or(s.frame, |(_, pauses)| pauses.frame_without(s.frame));
                format!("{frame} {}\n", s.port)
            });
            let start = start.unwrap_or_default();
            let cluster = vol.cluster_size().max(1) as u64;
            let on_disk = |size: u64| size.div_ceil(cluster) * cluster;
            let free_bytes = |vol: &Fat32Volume| u64::from(vol.free_clusters()) * cluster;
            // The room for replays: what is free plus what the launcher's own replays there take, less the
            // reserve. The practiced replay first, then the newest; an older one gives way to a newer one.
            let mut room = free_bytes(vol).saturating_sub(CARD_RESERVE);
            for p in &synced {
                if let Some(e) = vol.lookup(p)?.filter(|e| !e.is_directory) {
                    room += on_disk(u64::from(e.size));
                }
            }
            let mut kept: Vec<(String, String, u64, bool)> = Vec::new();
            for (sd, local) in &wanted {
                let size = std::fs::metadata(local).map(|m| m.len()).unwrap_or(0);
                if size == 0 || size > MAX_REPLAY {
                    continue;
                }
                // A file of that size there already that the launcher didn't write (a player's own) takes no room.
                let theirs = !synced.iter().any(|p| p.eq_ignore_ascii_case(sd))
                    && vol.lookup(sd)?.is_some_and(|e| !e.is_directory && u64::from(e.size) == size);
                let size_on_card = if theirs { 0 } else { on_disk(size) };
                if size_on_card > room {
                    if must.as_deref() == Some(sd.as_str()) {
                        return Err(PpError::punch(format!("{NAME}'s SD card is full.")));
                    }
                    logs.push(format!("{NAME}: the card has room for {} of {} replays ({} bytes free)", kept.len(), wanted.len(), free_bytes(vol)));
                    break;
                }
                room -= size_on_card;
                kept.push((sd.clone(), local.clone(), size, theirs));
            }
            for p in synced.iter().filter(|p| !kept.iter().any(|(k, ..)| k.eq_ignore_ascii_case(p))) {
                vol.delete(p)?;
            }
            let mut on_card = Vec::new();
            sizes.retain(|sd, _| kept.iter().any(|(k, ..)| k == sd));
            for (sd, local, size, theirs) in &kept {
                let there = vol.lookup(sd)?.filter(|e| !e.is_directory).map(|e| u64::from(e.size));
                let ours = sizes.get(sd).filter(|s| s.0 == *size).map(|s| s.1);
                if !theirs && (there.is_none() || there != ours) {
                    let mut data = std::fs::read(local).map_err(|e| io(&e, "open", local))?;
                    if let Some((cut, _)) = without_pauses(&data) {
                        data = cut;
                    }
                    sizes.insert(sd.clone(), (*size, data.len() as u64));
                    if there != Some(data.len() as u64) {
                        vol.write_file(sd, &data)?;
                        written.push((sd.clone(), data));
                    }
                }
                on_card.push(sd.clone());
            }
            for (path, text) in [(LIST_MARKER_PATH, "1\n".to_owned()), (AUTOPLAY_PATH, request), (AUTOPLAY_AT_PATH, start)] {
                // Written only when it changes (for the request, no file and an empty one are both none).
                let had = if vol.lookup(path)?.is_some() { vol.read_file(path)? } else { Vec::new() };
                if had != text.as_bytes() {
                    vol.write_file(path, text.as_bytes())?;
                    written.push((path.to_owned(), text.into_bytes()));
                }
            }
            let names: Vec<String> = written.iter().map(|w| w.0.clone()).collect();
            Ok((written, (names, logs, on_card, sizes)))
        })
        .await?;
        for l in logs {
            self.log(l);
        }
        let text = serde_json::to_string(&on_card).unwrap_or_default();
        tokio::fs::write(&synced_file, text).await.map_err(|e| io(&e, "open", &synced_file))?;
        // (Without it every replay is read again next time, nothing more.)
        let _ = tokio::fs::write(&sizes_file, serde_json::to_string(&sizes).unwrap_or_default()).await;
        let (replays, files): (Vec<String>, Vec<String>) = names.into_iter().partition(|n| n.to_lowercase().ends_with(".brep"));
        if !files.is_empty() || !replays.is_empty() {
            self.log(format!("{NAME}: wrote {} and {} replays on its card ({} there)", if files.is_empty() { "no file".to_owned() } else { files.join(", ") }, replays.len(), on_card.len()));
        }
        Ok(self.card_image())
    }

    /// Stops a download or card copy that is running.
    pub fn cancel(&self) {
        if let Some(a) = &self.st().abort {
            a.abort();
        }
    }

    fn progress(&self, phase: JobPhase, current: f64, total: f64) {
        let mut changed = false;
        let report;
        {
            let mut st = self.st();
            if let Some(job) = st.job.as_mut() {
                if job.phase != phase {
                    *job = ProjectPunchJob { kind: job.kind, phase, current, total };
                    changed = true;
                }
            }
            // throttleProgress(..., 150)
            let t = js::date_now();
            report = current == 0.0 || current >= total || t - st.last_report >= 150.0;
            if report {
                st.last_report = t;
                if let Some(job) = st.job.as_mut() {
                    job.current = current;
                    job.total = total;
                }
            }
        }
        if changed {
            self.emit_later();
        }
        if report && self.st().job.is_some() {
            self.emit_later();
        }
    }

    /// Downloads the latest release (or the pinned tag) and puts it on the card: a fresh copy of
    /// P+'s card when there is none or it is from another P+ release, else only its files are rewritten.
    pub async fn install(&self) -> PpResult<ProjectPunchState> {
        if self.st().running {
            return Err(PpError::punch("Close Training Mode's game first."));
        }
        if self.st().job.is_some() {
            return Err(PpError::punch("Training Mode is already being downloaded."));
        }
        let abort = Abort::default();
        {
            let mut st = self.st();
            st.abort = Some(abort.clone());
            st.last_error = None;
        }
        let before = self.read_manifest().await;
        {
            let mut st = self.st();
            st.job = Some(ProjectPunchJob { kind: if before.is_some() { JobKind::Update } else { JobKind::Install }, phase: JobPhase::Download, current: 0.0, total: 0.0 });
            st.last_report = f64::NEG_INFINITY;
        }
        self.emit().await;
        let result = {
            let _lock = self.0.lock.lock().await;
            self.install_inner(&abort).await
        };
        if let Err(err) = &result {
            if !err.is_cancelled() {
                self.st().last_error = Some(err.message.clone());
                self.log(format!("Training Mode: {}", err.message));
            } else {
                self.log("Training Mode: cancelled".into());
            }
        }
        // The zip is only needed while its files are written (also after a failure or Cancel).
        let _ = ppo_common::node_fs::rm(node_path::join(&[&self.0.opts.root, "download"]), RM_RF).await;
        {
            let mut st = self.st();
            st.job = None;
            st.abort = None;
        }
        self.emit().await;
        result?;
        Ok(self.state(false).await)
    }

    async fn install_inner(&self, abort: &Abort) -> PpResult<()> {
        let check = || if abort.aborted() { Err(PpError::cancelled()) } else { Ok(()) };
        let release = self.latest(true).await.unwrap_or_else(default_release);
        check()?;
        let root = self.0.opts.root.clone();
        ppo_common::fs_stat::create_dir_all_async(&root).await.map_err(|e| io(&e, "mkdir", &root))?;
        let zip = self.download(&release, abort).await?;
        check()?;
        let files = read_zip(zip.clone(), release.version.clone()).await?;
        check()?;

        let source = (self.0.opts.source_card)();
        let Ok(source_stat) = ppo_common::fs_stat::metadata_async(&source).await else {
            return Err(PpError::punch(format!("Project+'s SD card was not found at {source}. Press Play once to get Project+.")));
        };
        let source_size = source_stat.len();
        let pplus_release = (self.0.opts.pplus_release)();
        if let Some(other) = (self.0.opts.other_pplus_build)(source.clone(), pplus_release.clone()).await {
            return Err(PpError::punch(format!("Project+'s SD card is on {}, not {pplus_release}. Press Play first.", pplus_build_name(&other))));
        }
        let before = self.read_manifest().await;
        let card_size = ppo_common::fs_stat::metadata_async(self.card_image()).await.map_or(0, |m| m.len());
        // The manifest goes first: an interrupted card is never taken for a whole one.
        rm_file(&self.manifest_file()).await?;
        let boots_to_training = match &before {
            Some(b) if b.get("pplusRelease").and_then(Value::as_str) == Some(pplus_release.as_str()) && card_size == source_size => {
                self.progress(JobPhase::Card, 0.0, 1.0);
                let previous: Vec<String> = b["files"].as_array().into_iter().flatten().filter_map(|f| f.get("path").and_then(Value::as_str).map(str::to_owned)).collect();
                let boots = self.write_files(self.card_image(), files.clone(), previous).await?;
                self.progress(JobPhase::Card, 1.0, 1.0);
                boots
            }
            _ => self.fresh_card(&source, source_size, files.clone(), abort).await?,
        };
        let manifest = json!({
            "v": 1,
            "version": release.version,
            "pack": TRAINING_PACK,
            "files": files.iter().map(|(p, d)| json!({ "path": p, "sha256": sha256(d), "size": d.len() })).collect::<Vec<_>>(),
            "pplusRelease": pplus_release,
            "bootsToTraining": boots_to_training,
            "sourceSize": source_size,
            "installedAt": ppo_settings::js_json::date_to_iso_string(js::date_now()).unwrap_or_default(),
        });
        let tmp = format!("{}.tmp", self.manifest_file());
        let text = serde_json::to_string_pretty(&manifest).unwrap_or_default() + "\n";
        tokio::fs::write(&tmp, text).await.map_err(|e| io(&e, "open", &tmp))?;
        ppo_common::node_fs::rename(&tmp, self.manifest_file()).await.map_err(PpError::from)?;
        rm_file(&zip).await?;
        self.log(format!(
            "Training Mode {} {} on {} ({} files{})",
            release.version,
            match &before {
                Some(b) => format!("replaced {}", b["version"].as_str().unwrap_or_default()),
                None => "installed".into(),
            },
            self.card_image(),
            files.len(),
            if boots_to_training { ", boots to Training" } else { "" }
        ));
        Ok(())
    }

    async fn download(&self, release: &ProjectPunchRelease, abort: &Abort) -> PpResult<String> {
        let base = node_path::basename(&release.asset_name);
        let safe: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || "_.+-".contains(c) { c } else { '_' }).collect();
        let dir = node_path::join(&[&self.0.opts.root, "download"]);
        let file = node_path::join(&[&dir, &safe]);
        ppo_common::fs_stat::create_dir_all_async(&dir).await.map_err(|e| io(&e, "mkdir", &dir))?;
        let transport = self.transport();
        let headers: [(&'static str, String); 1] = [("User-Agent", USER_AGENT.into())];
        let res = {
            let fetched = fetch_retrying(
                || {
                    let t = transport.clone();
                    let (url, headers) = (release.url.clone(), headers.clone());
                    let a = abort.clone();
                    async move {
                        tokio::select! {
                            biased;
                            () = a.wait() => Err(JsError::error("This operation was aborted")),
                            r = t.fetch(&url, &headers) => r,
                        }
                    }
                },
                || abort.aborted(),
                |err: &JsError| self.log(format!("Training Mode: no answer from the download's site, asking again ({})", fetch_error_message(err))),
                &NO_ANSWER_RETRY_MS,
            )
            .await;
            match fetched {
                Ok(res) => res,
                Err(err) => {
                    if abort.aborted() {
                        return Err(PpError::cancelled());
                    }
                    return Err(PpError::punch(format!("Could not download Training Mode ({})", fetch_error_message(&err))));
                }
            }
        };
        if !(200..=299).contains(&res.status) || res.body.is_none() {
            return Err(PpError::punch(format!("Could not download Training Mode: HTTP {}", res.status)));
        }
        let mut got = 0usize;
        let size = release.size;
        let data = read_body(res, Some(abort), |n| {
            got += n;
            if got as f64 > MAX_ZIP {
                return Err(PpError::punch("Training Mode's download is larger than expected."));
            }
            self.progress(JobPhase::Download, got as f64, size.max(got as f64));
            Ok(())
        })
        .await;
        let data = match data {
            Ok(d) => d,
            Err(_) if abort.aborted() => return Err(PpError::cancelled()),
            Err(BodyError::Punch(e)) => return Err(e),
            Err(BodyError::Js(e)) => return Err(PpError { kind: crate::error::Kind::Error, name: if e.class == ppo_common::fetch_error::ErrorClass::TypeError { "TypeError" } else { "Error" }.into(), message: e.message().to_owned(), install: None }),
            Err(BodyError::Aborted) => return Err(PpError::cancelled()),
        };
        if data.len() as f64 != release.size || release.sha256.as_ref().is_none_or(|s| sha256(&data) != *s) {
            return Err(PpError::punch("Training Mode's download is damaged (its size or sha256 does not match). Try again."));
        }
        write_file_in_three_calls(&file, data).await?;
        Ok(file)
    }

    async fn fresh_card(&self, source: &str, source_size: u64, files: Written, abort: &Abort) -> PpResult<bool> {
        let card = self.card_image();
        let partial = format!("{card}.partial");
        rm_file(&card).await?;
        rm_file(&partial).await?;
        const WHAT: &str = "Training Mode's SD card";
        ensure_free_space(&self.0.opts.root, source_size as f64, WHAT, None).await?;
        self.log(format!("Training Mode: copying Project+'s SD card {source} to {partial}"));
        let result: PpResult<bool> = async {
            let me = self.clone();
            let a = abort.clone();
            let clone = self.0.opts.clone.clone().map(|f| {
                Box::new(move |s: &std::path::Path, d: &std::path::Path| f(s.to_string_lossy().into_owned(), d.to_string_lossy().into_owned()))
                    as Box<dyn FnOnce(&std::path::Path, &std::path::Path) -> ppo_common::copy_file::BoxFuture<'static, Result<(), NodeError>> + Send>
            });
            copy_file_with_progress::<PpError>(
                source,
                &partial,
                CopyOptions {
                    on_progress: Some(Box::new(move |c, t| {
                        if a.aborted() {
                            return Err(PpError::cancelled());
                        }
                        me.progress(JobPhase::Card, c as f64, t as f64);
                        Ok(())
                    })),
                    sync_every: CARD_SYNC_BYTES,
                    clone,
                    ..CopyOptions::default()
                },
            )
            .await?;
            if abort.aborted() {
                return Err(PpError::cancelled());
            }
            let boots = self.write_files(partial.clone(), files, Vec::new()).await?;
            ppo_common::node_fs::rename(&partial, &card).await.map_err(PpError::from)?;
            Ok(boots)
        }
        .await;
        match result {
            Ok(b) => Ok(b),
            Err(err) => {
                let _ = rm_file(&partial).await;
                match err.install.clone() {
                    Some(install) => Err(as_disk_space_error(install, &self.0.opts.root, WHAT, Some(source_size as f64), None).await.into()),
                    None => Err(err),
                }
            }
        }
    }

    /// Writes the release's files on `image` (deleting the previous release's that it no longer
    /// has, Project Punch's among them, and our online plugin should it be there), brings the
    /// codesets up to date, then checks the FAT and reads every file back. True when the boot code
    /// was found (TMM boots to Training through it).
    async fn write_files(&self, image: String, files: Written, previous: Vec<String>) -> PpResult<bool> {
        let (boots, logs) = change_card(image, move |vol| {
            let keep: Vec<String> = files.iter().map(|f| f.0.to_lowercase()).collect();
            for p in previous.iter().map(String::as_str).chain([PLUGIN_SD_PATH]) {
                if !keep.contains(&p.to_lowercase()) {
                    vol.delete(p)?;
                }
            }
            for (p, d) in &files {
                vol.write_file(p, d)?;
            }
            let (written, boots, logs) = patch_codesets(vol)?;
            let mut all = files.clone();
            all.extend(written);
            Ok((all, (boots, logs)))
        })
        .await?;
        for l in logs {
            self.log(l);
        }
        Ok(boots.iter().any(|b| b == BOOT_CODESETS[0]))
    }

    /// Deletes the card and everything else in the folder.
    pub async fn remove(&self) -> PpResult<()> {
        if self.st().running {
            return Err(PpError::punch("Close Training Mode's game first."));
        }
        if self.st().job.is_some() {
            return Err(PpError::punch("Training Mode is being downloaded. Cancel that first."));
        }
        {
            let _lock = self.0.lock.lock().await;
            ppo_common::node_fs::rm(&self.0.opts.root, RM_RF).await?;
        }
        self.st().last_error = None;
        self.log(format!("Training Mode: removed {}", self.0.opts.root));
        self.emit().await;
        Ok(())
    }
}

/// `{ recursive: true, force: true }` of `fs.promises.rm`.
const RM_RF: ppo_common::node_fs::RmOptions = ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 };

/// `fs.promises.rm(file, { force: true })`, libuv's calls (ppo-common's `node_fs::rm`): a file another
/// program holds open shared for delete is left pending, one held without it is EBUSY.
async fn rm_file(path: &str) -> PpResult<()> {
    Ok(ppo_common::node_fs::rm(path, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await?)
}

// The file calls after the download's last progress, one after the other.
//
// A state asked for with `void this.emit()` (a progress, a new phase) reads `job`, `lastError` and
// the release only after its three file calls (the manifest's read, the card's stat, P+'s card's
// stat), each a trip through Node's thread pool. Between the download's last progress and the
// install recording a zip that cannot be read, there are at least seven such trips, one
// after the other: `writeFile` of the zip (open, write, close), node-stream-zip's open (open,
// fstat, a read of the end) and its `close()`. So that progress state is made before the error is
// set and is sent with `error: null`, and only then the state with the error; where the error
// comes with no file call between (a damaged download), the progress state carries it. With two
// trips there (the whole write, the whole zip read in one blocking call) the progress state at
// times read the error already, so these two make all the trips: the write as three, and the zip's
// file opened, its size asked and closed around the read.

/// `fs.promises.writeFile(file, data)`: open, write, close, each a blocking call of its own.
async fn write_file_in_three_calls(file: &str, data: Vec<u8>) -> PpResult<()> {
    use tokio::io::AsyncWriteExt;
    let mut f = tokio::fs::File::create(file).await.map_err(|e| io(&e, "open", file))?;
    f.write_all(&data).await.map_err(|e| io(&e, "write", file))?;
    f.flush().await.map_err(|e| io(&e, "write", file))?;
    let f = f.into_std().await;
    let _ = tokio::task::spawn_blocking(move || drop(f)).await;
    Ok(())
}

/// The release's files out of its zip: entries under `Project+/`, our plugin left out.
async fn read_zip(file: String, version: String) -> PpResult<Written> {
    // node-stream-zip's open (the read below reports its failure, as it did; its fstat's answer was
    // never used).
    let handle = match tokio::fs::File::open(&file).await {
        Ok(f) => Some(f.into_std().await),
        Err(_) => None,
    };
    let read = read_zip_blocking(file, version).await;
    // `await zip.close()`.
    let _ = tokio::task::spawn_blocking(move || drop(handle)).await;
    read
}

async fn read_zip_blocking(file: String, version: String) -> PpResult<Written> {
    tokio::task::spawn_blocking(move || {
        let read = || -> PpResult<Written> {
            let zip = StreamZip::open(&file)?;
            let mut files: Written = Vec::new();
            let mut total = 0u64;
            for e in zip.entries().iter().filter(|e| !e.is_directory) {
                let Some(sd_path) = card_path_of(&e.name) else { continue };
                if sd_path.to_lowercase() == PLUGIN_SD_PATH.to_lowercase() {
                    continue;
                }
                total += e.size;
                if files.len() >= MAX_FILES || e.size > MAX_FILE || total > MAX_TOTAL {
                    return Err(PpError::punch(format!("Training Mode {version}'s zip is larger than expected.")));
                }
                let mut stream = zip.stream(&e.name)?;
                let mut data = Vec::new();
                while let Some(piece) = stream.next()? {
                    data.extend_from_slice(&piece);
                }
                files.push((sd_path, data));
            }
            // /^\/Project\+\/pf\/plugins\/[^/]+\.rel$/i
            let is_plugin = |p: &str| {
                let l = p.to_lowercase();
                l.strip_prefix("/project+/pf/plugins/").is_some_and(|rest| rest.len() > 4 && rest.ends_with(".rel") && !rest.contains('/'))
            };
            if !files.iter().any(|f| is_plugin(&f.0)) {
                return Err(PpError::punch(format!("Training Mode {version}'s zip has no plugin in Project+/pf/plugins.")));
            }
            Ok(files)
        };
        read().map_err(|err| if err.is_punch() { err } else { PpError::punch(format!("Training Mode {version}'s zip could not be read: {}", err.message)) })
    })
    .await
    .unwrap_or_else(|e| Err(PpError::error(e.to_string())))
}

/// The card's codesets with BootToCSS as P+ has it (TMM boots to Training) and the Training controller codes; only
/// a codeset that changes is written. `(written, boots, log lines)`.
fn patch_codesets(vol: &mut Fat32Volume) -> PpResult<(Written, Vec<String>, Vec<String>)> {
    let mut written: Written = Vec::new();
    let mut boots = Vec::new();
    let mut logs = Vec::new();
    for codeset in BOOT_CODESETS {
        if vol.lookup(codeset)?.is_none() {
            continue;
        }
        let before = vol.read_file(codeset)?;
        // BootToCSS boots to Versus (undone where an older launcher pointed it at Training for
        // Project Punch): TMM turns that into Training at boot.
        let Some(versus) = restore_boot_to_versus(&before) else {
            logs.push(format!("Training Mode: no BootToCSS default case in {codeset}; it boots as P+ does"));
            continue;
        };
        boots.push(codeset.to_owned());
        let data = match add_menu_pad_codes(&versus) {
            Some(d) => d,
            None => {
                logs.push(format!("Training Mode: {codeset} took no Training controller codes (no codeset end, or no room); Training plays on port 1 only"));
                versus
            }
        };
        if data != before {
            vol.write_file(codeset, &data)?;
            written.push((codeset.to_owned(), data));
        }
    }
    Ok((written, boots, logs))
}

/// Runs `change` on `image` opened for writing, then checks the FAT (no problem it did not have
/// before) and reads back the files `change` returns as written.
async fn change_card<T: Send + 'static>(image: String, change: impl FnOnce(&mut Fat32Volume) -> PpResult<(Written, T)> + Send + 'static) -> PpResult<T> {
    tokio::task::spawn_blocking(move || -> PpResult<T> {
        let mut vol = Fat32Volume::open_with(&image, true)?;
        let run = (|| -> PpResult<(Vec<String>, Written, T, Vec<String>)> {
            let before = vol.check();
            let (written, extra) = change(&mut vol)?;
            vol.flush()?;
            let after = vol.check();
            Ok((before, written, extra, after))
        })();
        let closed = vol.close();
        let (before, written, extra, after) = run?;
        closed?;
        let added: Vec<String> = after.into_iter().filter(|p| !before.contains(p)).collect();
        if !added.is_empty() {
            return Err(PpError::punch(format!("Training Mode's SD card failed its check: {}", added.iter().take(3).cloned().collect::<Vec<_>>().join("; "))));
        }
        if written.is_empty() {
            return Ok(extra);
        }
        let mut fat = FatImage::open(&image)?;
        let check = (|| -> PpResult<()> {
            for (p, d) in &written {
                if sha256(&fat.read_file(p)?) != sha256(d) {
                    return Err(PpError::punch(format!("{p} does not read back from Training Mode's SD card.")));
                }
            }
            Ok(())
        })();
        let _ = fat.close();
        check?;
        Ok(extra)
    })
    .await
    .unwrap_or_else(|e| Err(PpError::error(e.to_string())))
}
