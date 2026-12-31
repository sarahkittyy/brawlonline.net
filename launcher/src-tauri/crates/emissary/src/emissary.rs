//! EmissaryRecomp (https://github.com/kalomaze/EmissaryRecomp, GPLv3): Super Smash Bros.
//! Brawl statically recompiled into a native PC program, with Brawl Online's rollback. An add-on: the
//! launcher downloads its release for this computer, keeps it up to date and removes it
//! (docs/design/brawl-recompiled.md §5). It plays the player's own Brawl disc: the Settings disc
//! image itself, read in place, when its program reads images (`--probe-disc`, EmissaryRecomp PR
//! #19), or else its files, extracted once from that image with the bundled DolphinTool.
//!
//! On disk, `<netplay>/emissary-recomp/`:
//!   portable.txt, UserData/     the game's settings, saves and logs (the runtime looks for
//!                               portable.txt up to 4 folders above its program, so they outlive
//!                               every version)
//!   versions/<tag>/             a release's program: CI's builds have `WiiCompiled[.exe]` with its
//!                               DLLs, Sys/ and wii_bootstrap/ at the top; upstream's v0.6.0 had
//!                               `engine/brawl-engine[.exe]` (it plays no one online). Without the
//!                               upstream launcher (whose updater would replace files under us) and
//!                               without the release's own portable.txt and UserData. On Windows,
//!                               engine_usa_v2.dll (the engine for processors without AVX2) only
//!                               when this computer's loader names it (missingEngine): releases
//!                               since the split ship it in -Windows-OldCPU.zip
//!   program/                    the version that plays, as hard links of its folder: Play starts
//!                               the game from here, never from versions/<tag>/, as Windows keeps a
//!                               program's volume in its mixer by the program's path (linkProgram)
//!   current.json                the version that plays (its program, its manifest, what it can do)
//!   staged.json                 a newer version, downloaded while the game ran: played next time
//!   game/DATA/                  the disc's game partition (sys/, files/), when the program can't read
//!                               the image in place; game.json says whose (or that the image plays)
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_common::fetch_error::{fetch_retrying, NoAnswer, NO_ANSWER_RETRY_MS};
use ppo_common::js;
use ppo_common::move_tree::{move_tree_node as move_tree, MoveTreeOptions};
use ppo_common::node_path::{self, basename, dirname, join};
use ppo_common::node_spawn::{self, NodeChild, NodeChildOutput, NodeSpawnOptions, NodeStdio};
use ppo_common::remove_tree::{remove_tree_node as remove_tree, remove_tree_node_with as remove_tree_with, RemoveTreeOptions};
use regex::Regex;
use serde_json::{Map, Value};
use sha2::Digest;

use crate::abort::{AbortController, AbortSignal};
use crate::error::{EmissaryError, EmissaryResult, Kind};
use crate::fetch::{Fetch, FetchInit, NodeLikeFetch, Response};
use crate::fsx;
use crate::js_number;
use crate::launch::{config_interpolates, unlink_brawl_save, unlink_shared};
use crate::types::*;

pub const EMISSARY_FOLDER: &str = "emissary-recomp";
/// `<emissary-recomp>/playback/`: the program that plays replays and spectated games, beside the one
/// Play runs (prepareForPlayback). Its own portable.txt and UserData (the runtime finds portable.txt
/// above its program), so it never touches the NAND, card or settings of a game that is open.
pub const EMISSARY_PLAYBACK_FOLDER: &str = "playback";
/// `<emissary-recomp>/multiview-<n>/`: Multiview's cells (docs/design/multiview.md), each a playback program of its
/// own, as `playback/` is: four games at once never share a UserData.
pub const EMISSARY_MULTIVIEW_FOLDERS: [&str; 4] = ["multiview-1", "multiview-2", "multiview-3", "multiview-4"];
/// `<emissary-recomp>/snapshot-maker/`: the program that makes a game switch's snapshots, hidden
/// (prepareForSnapshotMaker, docs/design/game-switch.md §4.7), with a portable root of its own as
/// the playback program has.
pub const EMISSARY_MAKER_FOLDER: &str = "snapshot-maker";
/// `<emissary-recomp>/program/` and `playback/program/`: the folder the game starts from, the same
/// one for every version (linkProgram).
pub const EMISSARY_PROGRAM_FOLDER: &str = "program";
/// In a linked program folder once every file of the release is linked in.
const MIRROR_DONE: &str = ".brawl-online-linked";
pub const EMISSARY_API: &str = "https://api.github.com/repos/kalomaze/EmissaryRecomp/releases";
pub const DOWNLOAD_PREFIX: &str = "https://github.com/kalomaze/EmissaryRecomp/releases/download/";
/// github.com's page of the latest release, which redirects to `/releases/tag/<tag>`: the tag
/// without the API (releaseFromPages).
pub const EMISSARY_LATEST_PAGE: &str = "https://github.com/kalomaze/EmissaryRecomp/releases/latest";
const TAG_PAGE_PREFIX: &str = "https://github.com/kalomaze/EmissaryRecomp/releases/tag/";

const MAX_ARCHIVE: f64 = 1024.0 * 1024.0 * 1024.0;
const RELEASE_TTL_MS: f64 = 10.0 * 60.0 * 1000.0;
/// Play asks for the latest release again when it was last asked longer ago than this (as the
/// launcher's own update check before Dolphin starts), and waits for the answer at
/// most PLAY_CHECK_TIMEOUT_MS: past it (offline, GitHub down) the installed release plays.
pub const PLAY_CHECK_MAX_AGE_MS: f64 = 60.0 * 1000.0;
pub const PLAY_CHECK_TIMEOUT_MS: f64 = 5000.0;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
/// The game partition of NTSC-U Brawl, extracted (6.8 GB).
pub const GAME_FILES_BYTES: f64 = 7_300_000_000.0;
/// An unpacked release is about twice its archive (two engines of ~180 MB, compressed ~2:1).
const UNPACK_FACTOR: f64 = 2.2;

const PORTABLE_TEXT: &str = "Brawl Online's EmissaryRecomp: settings, saves and logs stay in the UserData folder next to this file.\n";

/// The Windows engine for processors without AVX2/FMA (x86-64-v2).
pub const OLD_CPU_ENGINE: &str = "engine_usa_v2.dll";
/// In a loader that answers `--engine` (older ones would start the game instead).
const ENGINE_QUERY: &str = "--engine";
/// How long `WiiCompiled.exe --engine` may take (an antivirus scans a new program first).
const ENGINE_QUERY_TIMEOUT_MS: u64 = 20_000;
/// How long `--probe-disc` may take: a freshly installed program starts slowly (antivirus scans, a cold disk).
const PROBE_TIMEOUT_MS: u64 = 180_000;

const USER_AGENT: &str = "BrawlOnline-Launcher";

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap())
}

/// The release archive for `platform` (Node's name), as a test of its name; `None`: none. `arch` is
/// the machine's (an x64 launcher on Apple silicon runs under Rosetta): the macOS build is for Apple
/// silicon only, so an Intel Mac has none.
pub fn asset_pattern(platform: &str, arch: &str) -> Option<&'static Regex> {
    static WIN: OnceLock<Regex> = OnceLock::new();
    static LINUX: OnceLock<Regex> = OnceLock::new();
    static MAC: OnceLock<Regex> = OnceLock::new();
    match platform {
        "win32" => Some(re(&WIN, r"(?i)-Windows\.zip$")),
        "linux" => Some(re(&LINUX, r"(?i)-Linux\.tar\.gz$")),
        "darwin" if arch == "arm64" => Some(re(&MAC, r"(?i)-macOS\.tar\.gz$")),
        _ => None,
    }
}

/// The download holding only `EmissaryRecomp/engine_usa_v2.dll` (EmissaryRecomp's tools/release.py,
/// since the split). Its name doesn't end in -Windows.zip (asset_pattern).
fn old_cpu_asset() -> &'static Regex {
    static OLD: OnceLock<Regex> = OnceLock::new();
    re(&OLD, r"(?i)-Windows-OldCPU\.zip$")
}

/// The program inside a version folder of upstream's v0.6.0 layout.
pub fn engine_relative_path(platform: &str) -> String {
    join(&["engine", if platform == "win32" { "brawl-engine.exe" } else { "brawl-engine" }])
}

/// The program inside a version folder of CI's builds (with Brawl Online's core). On macOS it is
/// inside Emissary.app (the Dock, the menu bar and Cmd-Tab show "Emissary" and its icon), whose
/// program uses the files beside the bundle.
pub fn wii_compiled_relative_path(platform: &str) -> String {
    match platform {
        "win32" => "WiiCompiled.exe".into(),
        "darwin" => join(&["Emissary.app", "Contents", "MacOS", "Emissary"]),
        _ => "WiiCompiled".into(),
    }
}

/// Where a release's program may be, the newer layout first (a macOS build without its app bundle: WiiCompiled).
pub fn program_relative_paths(platform: &str) -> Vec<String> {
    let mut out = vec![wii_compiled_relative_path(platform)];
    if platform == "darwin" {
        out.push("WiiCompiled".into());
    }
    out.push(engine_relative_path(platform));
    out
}

/// `/^[\w.+-]{1,max}$/` (JavaScript's `\w` is ASCII).
pub fn is_tag(text: &str, max: usize) -> bool {
    let n = js::length(text);
    n >= 1 && n <= max && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
}

/// `manifest.json` (EmissaryManifest), or `None` when it is not one.
pub fn parse_manifest(v: &Value) -> Option<EmissaryManifest> {
    let m = v.as_object()?;
    let version = m.get("version")?.as_str()?;
    let brawl_online = m.get("brawlOnline")?.as_str()?;
    let protocol = m.get("protocol")?.as_f64()?;
    if !js::is_integer(protocol) {
        return None;
    }
    Some(EmissaryManifest { version: js::slice(version, 0, Some(40)), brawl_online: js::slice(brawl_online, 0, Some(64)), protocol })
}

/// A release as GitHub's API describes it (`/releases/latest`, `/releases/tags/<tag>`), its archive for `platform`.
pub fn parse_release(v: &Value, platform: &str, arch: &str) -> EmissaryResult<EmissaryRelease> {
    let tag = v.get("tag_name").and_then(Value::as_str).filter(|t| is_tag(t, 40));
    let (Some(tag), Some(assets)) = (tag, v.get("assets").and_then(Value::as_array)) else {
        return Err(EmissaryError::emissary("GitHub sent no Emissary release."));
    };
    let Some(pattern) = asset_pattern(platform, arch) else {
        return Err(EmissaryError::emissary("Emissary has no release for this computer yet."));
    };
    // The asset whose name matches, when it is one to download; None: none; Some(None): not a valid one.
    let asset_of = |wanted: &Regex| -> Option<Option<EmissaryAsset>> {
        let asset = assets.iter().find(|a| a.get("name").and_then(Value::as_str).is_some_and(|n| wanted.is_match(n)))?;
        let url = asset.get("browser_download_url").and_then(Value::as_str).filter(|u| u.starts_with(DOWNLOAD_PREFIX));
        let size = asset.get("size").and_then(Value::as_f64).filter(|s| *s > 0.0 && *s <= MAX_ARCHIVE);
        let (Some(url), Some(size)) = (url, size) else {
            return Some(None);
        };
        static DIGEST: OnceLock<Regex> = OnceLock::new();
        let sha256 = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|d| re(&DIGEST, r"(?i)^sha256:([0-9a-f]{64})$").captures(d))
            .map(|c| c[1].to_ascii_lowercase());
        Some(Some(EmissaryAsset { asset_name: asset["name"].as_str().unwrap_or_default().to_owned(), url: url.to_owned(), size, sha256 }))
    };
    let Some(Some(asset)) = asset_of(pattern) else {
        return Err(EmissaryError::emissary(format!("Emissary {tag} has no download for this computer.")));
    };
    let manifest = assets.iter().find(|a| {
        a.get("name").and_then(Value::as_str) == Some("manifest.json")
            && a.get("browser_download_url").and_then(Value::as_str).is_some_and(|u| u.starts_with(DOWNLOAD_PREFIX))
    });
    Ok(EmissaryRelease {
        version: tag.to_owned(),
        asset_name: asset.asset_name,
        url: asset.url,
        size: asset.size,
        sha256: asset.sha256,
        old_cpu: if platform == "win32" { asset_of(old_cpu_asset()).flatten() } else { None },
        manifest_url: manifest.map(|m| m["browser_download_url"].as_str().unwrap_or_default().to_owned()),
        manifest: None,
    })
}

/// Release `tag` as GitHub's API would describe it (for parse_release), from its manifest.json:
/// EmissaryRecomp's tools/release.py lists every download there (`platforms.<name>.asset`, `size`,
/// `sha256`), in the same release. For when the API refuses (releaseFromPages).
pub fn release_from_manifest(tag: &str, manifest: &Value) -> EmissaryResult<Value> {
    let values: Vec<&Value> = match manifest.get("platforms") {
        Some(Value::Object(map)) => {
            // Object.values: whole-number keys first, ascending, then the others as written.
            let keys: Vec<String> = map.keys().cloned().collect();
            js::own_keys_in_order(&keys).iter().map(|k| &map[k]).collect()
        }
        Some(Value::Array(items)) => items.iter().collect(),
        _ => return Err(EmissaryError::emissary(format!("Emissary {tag}'s manifest.json lists no downloads."))),
    };
    let mut assets = vec![serde_json::json!({ "name": "manifest.json", "size": 1, "browser_download_url": format!("{DOWNLOAD_PREFIX}{tag}/manifest.json") })];
    for p in values {
        let Some(asset) = p.get("asset").and_then(Value::as_str).filter(|a| is_tag(a, 120)) else {
            continue;
        };
        let mut entry = Map::new();
        entry.insert("name".into(), asset.into());
        if let Some(size) = p.get("size") {
            entry.insert("size".into(), size.clone());
        }
        entry.insert("browser_download_url".into(), format!("{DOWNLOAD_PREFIX}{tag}/{asset}").into());
        if let Some(sha) = p.get("sha256").and_then(Value::as_str) {
            entry.insert("digest".into(), format!("sha256:{sha}").into());
        }
        assets.push(Value::Object(entry));
    }
    Ok(serde_json::json!({ "tag_name": tag, "assets": assets }))
}

/// `decodeURIComponent(text)`; its URIError's message when an escape is bad.
pub fn decode_uri_component(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()).ok_or("URI malformed")?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "URI malformed".to_owned())
}

/// Compares release tags by their numbers (`v0.7.10` after `v0.7.9`).
pub fn compare_tags(a: &str, b: &str) -> f64 {
    let nums = |t: &str| -> Vec<f64> {
        static DIGITS: OnceLock<Regex> = OnceLock::new();
        re(&DIGITS, r"[0-9]+").find_iter(t).map(|m| js::string_to_number(m.as_str())).collect()
    };
    let (x, y) = (nums(a), nums(b));
    for i in 0..x.len().max(y.len()) {
        let d = x.get(i).copied().unwrap_or(-1.0) - y.get(i).copied().unwrap_or(-1.0);
        if d != 0.0 {
            return d;
        }
    }
    // (UTF-16 order, not ICU's localeCompare: tags differ only where a capital meets another letter.)
    match js::compare(a, b) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}

/// `DolphinTool extract`'s progress line (`Extracting: <file> | 42%`), as a percent.
pub fn parse_extract_progress(line: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let m = re(&RE, r"^Extracting: [^\n\r\u2028\u2029]* \| ([0-9]{1,3})%[\t\n\x0B\x0C\r \u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000\uFEFF]*$").captures(js::trim(line))?;
    Some(js::string_to_number(&m[1]).min(100.0))
}

/// What a release supports, found by the switches its program reads. Play needs both: without the
/// read-only card the game would write into the online card the netplay Dolphin also boots, and
/// without Brawl Online's core (BRAWL_ONLINE_CORE: its online code, in-process) it plays no one.
/// EmissaryRecomp v0.6.0 has neither. (Records from before the core say `online`, for kalomaze's
/// companion, which is gone: they count as without it.) A record's features may lack the later ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryFeatures {
    pub read_only_card: bool,
    pub core: bool,
    /// It plays a replay or a spectated game itself (BRAWL_ONLINE_REPLAY_COMM).
    pub playback: bool,
    /// It reads the disc image in place (`WiiCompiled --probe-disc <image>`, EmissaryRecomp PR #19).
    pub disc_images: bool,
    /// Its core names a mod of Project+ to mm as Dolphin does (BRAWL_ONLINE_BOOT_FILE).
    pub plus_family: bool,
    /// It plays a search of several games (docs/design/game-switch.md §4.7).
    pub game_switch: bool,
    /// It makes a game switch's snapshot unseen (AURORA_HIDDEN_WINDOW, BRAWL_ONLINE_SNAPSHOT_MAKER).
    pub snapshot_maker: bool,
    /// Its core's game switch snapshots hold the Brawl save by its bytes (GameSwitchKept SaveStamp, 2026-12-09).
    pub save_content: bool,
    /// It keeps game switch snapshots on its own platform (BRAWL_ONLINE_SWITCH_SNAPSHOTS; off
    /// Windows, no snapshot maker runs without it: one booted the game hidden, kept nothing and ran
    /// until it was ended 2 minutes later, every hour, with a Dock icon on macOS).
    pub switch_snapshots: bool,
    /// It plays a Multiview cell: placed without a frame at its cell from `<comm>.window.json` (its log line
    /// "Multiview: the window at", EmissaryRecomp 984aa3f, v0.7.25). An older one ignores that file and
    /// opens an ordinary window there, framed and movable, so a cell plays in Dolphin instead.
    pub multiview: bool,
    /// See [`EmissaryRecomp::keeps_card_writes`].
    pub keeps_card_writes: bool,
    /// It opens the card and the Brawl save where they are (BRAWL_SD_IMAGE, BRAWL_SAVE_DIR), for a drive without
    /// links (exFAT, bug report #1208).
    pub card_in_place: bool,
}

/// The features' keys and the marker each is found by, in FEATURE_MARKERS' order.
pub const FEATURE_MARKERS: [(&str, &str); 12] = [
    ("readOnlyCard", "BRAWL_SD_VOLATILE_WRITES"),
    ("core", "BRAWL_ONLINE_CORE"),
    ("playback", "BRAWL_ONLINE_REPLAY_COMM"),
    ("discImages", "--probe-disc"),
    ("plusFamily", "BRAWL_ONLINE_BOOT_FILE"),
    ("gameSwitch", "game switch: kept a snapshot of"),
    ("snapshotMaker", "AURORA_HIDDEN_WINDOW"),
    ("saveContent", "save content {:016x}"),
    ("switchSnapshots", "BRAWL_ONLINE_SWITCH_SNAPSHOTS"),
    ("multiview", "Multiview: the window at"),
    ("keepsCardWrites", "BRAWL_SD_KEEP_WRITES"),
    ("cardInPlace", "BRAWL_SD_IMAGE"),
];

impl EmissaryFeatures {
    /// The feature of key `key` (FEATURE_MARKERS' names).
    pub fn get(&self, key: &str) -> bool {
        match key {
            "readOnlyCard" => self.read_only_card,
            "core" => self.core,
            "playback" => self.playback,
            "discImages" => self.disc_images,
            "plusFamily" => self.plus_family,
            "gameSwitch" => self.game_switch,
            "snapshotMaker" => self.snapshot_maker,
            "saveContent" => self.save_content,
            "switchSnapshots" => self.switch_snapshots,
            "multiview" => self.multiview,
            "keepsCardWrites" => self.keeps_card_writes,
            "cardInPlace" => self.card_in_place,
            _ => false,
        }
    }

    fn set(&mut self, key: &str) {
        match key {
            "readOnlyCard" => self.read_only_card = true,
            "core" => self.core = true,
            "playback" => self.playback = true,
            "discImages" => self.disc_images = true,
            "plusFamily" => self.plus_family = true,
            "gameSwitch" => self.game_switch = true,
            "snapshotMaker" => self.snapshot_maker = true,
            "saveContent" => self.save_content = true,
            "switchSnapshots" => self.switch_snapshots = true,
            "multiview" => self.multiview = true,
            "keepsCardWrites" => self.keeps_card_writes = true,
            "cardInPlace" => self.card_in_place = true,
            _ => {}
        }
    }

    /// As current.json writes them.
    pub fn to_value(self) -> Value {
        let mut m = Map::new();
        for (key, _) in FEATURE_MARKERS {
            m.insert(key.into(), self.get(key).into());
        }
        Value::Object(m)
    }
}

/// Whether `file` holds each of `markers` (read in chunks: the program is about 240 MB).
async fn file_holds(file: &str, markers: &[&str]) -> Vec<bool> {
    use tokio::io::AsyncReadExt;
    let mut found = vec![false; markers.len()];
    let overlap = markers.iter().map(|m| m.len()).max().unwrap_or(0).saturating_sub(1);
    let Ok(mut f) = tokio::fs::File::open(file).await else {
        return found;
    };
    let mut tail: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 4 * 1024 * 1024];
    loop {
        let n = match f.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let mut data = std::mem::take(&mut tail);
        data.extend_from_slice(&buffer[..n]);
        for (i, m) in markers.iter().enumerate() {
            found[i] = found[i] || memchr::memmem::find(&data, m.as_bytes()).is_some();
        }
        if found.iter().all(|f| *f) {
            break;
        }
        tail = data[data.len().saturating_sub(overlap)..].to_vec();
    }
    found
}

/// Scans the program's files (CI's WiiCompiled, v0.6.0's engine DLLs or Linux program) for the feature switches' names.
pub async fn release_features(program_dir: &str) -> EmissaryFeatures {
    let mut found = EmissaryFeatures::default();
    static TARGETS: OnceLock<Regex> = OnceLock::new();
    // Emissary: the macOS program, in Emissary.app/Contents/MacOS.
    let targets = re(&TARGETS, r"(?i)^(WiiCompiled(\.exe)?|Emissary|engine_usa[^\n\r\u2028\u2029]*\.dll|brawl-engine(\.exe)?|libengine[^\n\r\u2028\u2029]*\.so)$");
    let markers: Vec<&str> = FEATURE_MARKERS.iter().map(|(_, m)| *m).collect();
    for name in read_dir_names(program_dir).await.unwrap_or_default() {
        if !targets.is_match(&name) {
            continue;
        }
        let holds = file_holds(&join(&[program_dir, &name]), &markers).await;
        for (i, (key, _)) in FEATURE_MARKERS.iter().enumerate() {
            if holds[i] {
                found.set(key);
            }
        }
    }
    found
}

/// `fs.promises.readdir(dir)`: the names, in the system's order.
async fn read_dir_names(dir: &str) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(e) = entries.next_entry().await? {
        out.push(e.file_name().to_string_lossy().into_owned());
    }
    ppo_common::node_fs::sort_as_readdir(&mut out, |n| n);
    Ok(out)
}

/// `fs.promises.readdir(dir, { withFileTypes: true })`: names with (is a folder, is a link).
async fn read_dir_types(dir: &str) -> Result<Vec<(String, bool, bool)>, EmissaryError> {
    let mut out = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await.map_err(|e| EmissaryError::io(&e, "scandir", dir))?;
    while let Some(e) = entries.next_entry().await.map_err(|e| EmissaryError::io(&e, "scandir", dir))? {
        let t = e.file_type().await.map_err(|err| EmissaryError::io(&err, "scandir", dir))?;
        out.push((e.file_name().to_string_lossy().into_owned(), t.is_dir(), t.is_symlink()));
    }
    ppo_common::node_fs::sort_as_readdir(&mut out, |e| &e.0);
    Ok(out)
}

/// macOS: the app of `exe` (`Emissary.app/Contents/MacOS/Emissary`, the snapshot maker's linked copy) declares itself
/// a background app (LSUIElement), so the hidden maker never has a Dock icon. The recomp makes a hidden program an
/// accessory itself, but only once SDL has made its NSApp, and until then (~60 ms) the bundle had made it a regular
/// app, long enough for the Dock to show it. The Info.plist is a link to the installed app's: it is written anew, never
/// through the link. The copy's ad-hoc seal no longer matches it; macOS still starts the program the launcher spawns
/// (checked on macOS 27). A bare program (no app around it) is left alone.
pub async fn background_app(exe: &str) -> EmissaryResult<()> {
    if basename(&dirname(exe)) != "MacOS" {
        return Ok(());
    }
    let plist = join(&[&dirname(&dirname(exe)), "Info.plist"]);
    let bytes = tokio::fs::read(&plist).await.map_err(|e| EmissaryError::io(&e, "open", &plist))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let Some(at) = text.find("<dict>") else {
        return Ok(());
    };
    if text.contains("<key>LSUIElement</key>") {
        return Ok(());
    }
    let end = at + "<dict>".len();
    fsx::unlink(&plist).await?;
    let made = format!("{}\n  <key>LSUIElement</key><true/>{}", &text[..end], &text[end..]);
    tokio::fs::write(&plist, made).await.map_err(|e| EmissaryError::io(&e, "open", &plist))
}

/// current.json / staged.json (`Current`) and game.json (`GameFiles`): the object as it was read
/// (written back with every key it had), read through typed views.
#[derive(Debug, Clone, PartialEq)]
pub struct Record(pub Map<String, Value>);

impl Record {
    fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    fn num(&self, key: &str) -> f64 {
        self.0.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }

    pub fn version(&self) -> &str {
        self.str("version").unwrap_or("")
    }

    /// `record.features?.[key]`, when it is a boolean.
    fn feature(&self, key: &str) -> Option<bool> {
        self.0.get("features")?.get(key)?.as_bool()
    }

    /// `record.program`.
    fn program(&self) -> Option<&str> {
        self.str("program")
    }

    /// `record.manifest`, when it is one.
    fn manifest(&self) -> Option<&Map<String, Value>> {
        self.0.get("manifest")?.as_object()
    }

    fn image(&self) -> bool {
        self.0.get("image").is_some_and(truthy)
    }
}

/// JavaScript's truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The record plays online with this launcher: the read-only card, the core, and (with a manifest) our protocol.
fn plays_online(record: Option<&Record>) -> bool {
    let Some(r) = record else { return false };
    r.feature("readOnlyCard") == Some(true)
        && r.feature("core") == Some(true)
        && match r.0.get("manifest") {
            None | Some(Value::Null) => true,
            Some(m) if !truthy(m) => true,
            Some(m) => m.get("protocol").and_then(Value::as_f64) == Some(EMISSARY_PROTOCOL),
        }
}

/// `WiiCompiled --probe-disc <image>` (or a test double): its exit code (0: it reads the image) and its `disc-probe:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    pub code: Option<i32>,
    pub line: String,
}

pub type ProbeFn = Arc<dyn Fn(String, String, Option<AbortSignal>) -> BoxFuture<'static, Probed> + Send + Sync>;
/// Runs `DolphinTool extract` (or a test double): resolves on success, rejects with its error output.
/// The callback is told each percent.
pub type ExtractFn = Arc<dyn Fn(String, String, String, Arc<dyn Fn(f64) + Send + Sync>, AbortSignal) -> BoxFuture<'static, EmissaryResult<()>> + Send + Sync>;
/// Unpacks an archive into `dir` (a test double replaces it).
pub type UnpackFn = Arc<dyn Fn(String, String, AbortSignal) -> BoxFuture<'static, EmissaryResult<()>> + Send + Sync>;
/// Asks a loader which engine it starts on this computer (ask_engine, or a test double).
pub type EngineQuery = Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>;

pub struct EmissaryOptions {
    /// `<netplay>/emissary-recomp`.
    pub root: String,
    /// Node's name of the system (`process.platform` by default).
    pub platform: Option<String>,
    /// The machine's architecture (default `process.arch`; arm64 for an x64 launcher under Rosetta).
    pub arch: Option<String>,
    /// The Settings disc image, or None.
    pub iso_path: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The Settings disc is a valid NTSC-U Brawl image.
    pub iso_valid: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Checks the Settings disc again (iso_valid answers from the last check, which runs in the
    /// background at start-up and after the disc changes). Play waits for it: Play refuses a missing
    /// or invalid disc before it gets here, so "needs your disc" then only means "not checked yet".
    pub check_disc: Option<Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>>,
    /// The bundled DolphinTool.
    pub dolphin_tool: Arc<dyn Fn() -> String + Send + Sync>,
    /// Install this tag instead of the latest (`PPO_EMISSARY_TAG`, to test updates).
    pub tag: Option<String>,
    pub fetch: Option<Arc<dyn Fetch>>,
    pub extract: Option<ExtractFn>,
    pub probe: Option<ProbeFn>,
    pub unpack: Option<UnpackFn>,
    /// Asks a loader for its engine (ask_engine by default).
    pub ask_engine: Option<EngineQuery>,
    /// The processor features its program needs that this computer lacks (host_cpu.rs, x64 Linux:
    /// its one build needs AVX2); none by default. Any: the add-on is `needsNewerCpu`, Play uses Dolphin.
    pub missing_cpu: Vec<String>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub on_change: Option<Arc<dyn Fn(EmissaryState) + Send + Sync>>,
}

impl EmissaryOptions {
    /// The options with the rest left to their defaults.
    pub fn new(root: impl Into<String>, iso_path: Arc<dyn Fn() -> Option<String> + Send + Sync>, iso_valid: Arc<dyn Fn() -> bool + Send + Sync>, dolphin_tool: Arc<dyn Fn() -> String + Send + Sync>) -> Self {
        EmissaryOptions {
            root: root.into(),
            platform: None,
            arch: None,
            iso_path,
            iso_valid,
            check_disc: None,
            dolphin_tool,
            tag: None,
            fetch: None,
            extract: None,
            probe: None,
            unpack: None,
            ask_engine: None,
            missing_cpu: Vec::new(),
            log: None,
            on_change: None,
        }
    }
}

type SharedState = Shared<BoxFuture<'static, Result<EmissaryState, EmissaryError>>>;

#[derive(Default)]
struct Fields {
    release: Option<EmissaryRelease>,
    release_at: f64,
    release_error: Option<String>,
    job: Option<EmissaryJob>,
    abort: Option<AbortController>,
    last_error: Option<String>,
    running: bool,
    /// The install() that runs (Play waits for it).
    installing: Option<SharedState>,
    /// Play's progress (prepare_for_play), while it waits for a download.
    on_job: Option<Arc<dyn Fn(&EmissaryJob) + Send + Sync>>,
    /// How many replays or spectated games play in the playback program (prepare_for_playback).
    playback_running: u32,
    /// Whether a version plays replays, for records from before current.json said (prepare_for_playback).
    playback_feature: HashMap<String, bool>,
    /// Whether a version reads disc images, for records from before current.json said (reads_images).
    disc_images_feature: HashMap<String, bool>,
    /// Images a program refused (`--probe-disc`): program, image, its size and time; not asked again.
    probe_refused: HashSet<String>,
    /// Whether a version plays mods of Project+, for records from before current.json said (prepare_for_play).
    plus_family_feature: HashMap<String, bool>,
    /// The features of releases whose record is from before some of them were read (by version), read once.
    scanned_features: HashMap<String, Shared<BoxFuture<'static, EmissaryFeatures>>>,
    /// A snapshot maker runs from EMISSARY_MAKER_FOLDER: not removed or relinked meanwhile.
    maker_running: bool,
    /// The engine this computer's loader names (missing_engine), asked once while the launcher runs:
    /// never written down, so an install moved to another computer is asked again there.
    engine_answer: Option<String>,
}

struct Inner {
    opts: EmissaryOptions,
    platform: String,
    arch: String,
    fetch: Mutex<Arc<dyn Fetch>>,
    probe: Mutex<Option<ProbeFn>>,
    fields: Mutex<Fields>,
    /// `this.lock` (async-mutex): first come, first served.
    lock: tokio::sync::Mutex<()>,
}

/// Prepared program: `{ exe, version }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ExeVersion {
    pub exe: String,
    pub version: String,
}

/// `{ exe, version } | { fallback }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum PlayPrepared {
    Exe { exe: String, version: String },
    Fallback { fallback: EmissaryFallback },
}

/// `{ exe, version } | { why }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum Prepared {
    Exe { exe: String, version: String },
    Why { why: String },
}

impl Prepared {
    fn why(text: impl Into<String>) -> Self {
        Prepared::Why { why: text.into() }
    }
}

#[derive(Clone)]
pub struct EmissaryRecomp(Arc<Inner>);

fn now() -> f64 {
    js::date_now()
}

/// `new Date().toISOString()`.
fn iso_now() -> String {
    ppo_common::js_date::to_iso_string(now()).unwrap_or_default()
}

/// `fs.promises.mkdir(dir, { recursive: true })`.
async fn mkdir_p(dir: &str) -> EmissaryResult<()> {
    ppo_common::fs_stat::create_dir_all_async(dir).await.map_err(|e| EmissaryError::io(&e, "mkdir", dir))
}

/// `fs.promises.writeFile(file, text)`.
async fn write_file(file: &str, data: impl AsRef<[u8]>) -> EmissaryResult<()> {
    tokio::fs::write(file, data).await.map_err(|e| EmissaryError::io(&e, "open", file))
}

/// `fs.promises.rm(file, { force: true })` of a file.
async fn rm_force(file: &str) -> EmissaryResult<()> {
    ppo_common::node_fs::rm(file, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await.map_err(Into::into)
}

/// `err` as the player should read it (asDiskSpaceError): a disk-full error becomes
/// a DiskSpaceError; others are returned as they are.
async fn as_disk_space_error(err: EmissaryError, dir: &str, what: &str, need_bytes: Option<f64>) -> EmissaryError {
    if err.kind == Kind::DiskSpace || err.is_emissary() {
        return err;
    }
    let converted = ppo_dolphin_install::disk_space::as_disk_space_error(err.to_install(), dir, what, need_bytes, None).await;
    if converted.is_disk_space_error() {
        converted.into()
    } else {
        err
    }
}

/// A move another program kept failing (Windows: an antivirus scan of the new files), said so.
fn held_error(err: EmissaryError, what: &str) -> EmissaryError {
    if !matches!(err.code(), "EPERM" | "EACCES" | "EBUSY") {
        return err;
    }
    EmissaryError::emissary(format!(
        "Another program (often an antivirus scan) kept {what} open, so they could not be moved into place. Try again in a minute. ({})",
        err.message()
    ))
}

/// The file name a download is kept under: `/[^\w.+-]/g` made "_" (each UTF-16 unit).
fn download_name(asset_name: &str) -> String {
    let base = basename(asset_name);
    let mut out = String::new();
    for unit in base.encode_utf16() {
        let ok = unit < 128 && (char::from(unit as u8).is_ascii_alphanumeric() || matches!(unit as u8, b'_' | b'.' | b'+' | b'-'));
        out.push(if ok { char::from(unit as u8) } else { '_' });
    }
    out
}

/// `chmod(file, 0o755)`.
async fn chmod_755(file: &str) -> EmissaryResult<()> {
    let meta = ppo_common::fs_stat::metadata_async(file).await.map_err(|e| EmissaryError::io(&e, "chmod", file))?;
    let mut perms = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o755);
    }
    #[cfg(not(unix))]
    {
        // (libuv on Windows: 0o755 has the owner's write bit, so the file is not read-only.)
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
    }
    tokio::fs::set_permissions(file, perms).await.map_err(|e| EmissaryError::io(&e, "chmod", file))
}

impl EmissaryRecomp {
    pub fn new(opts: EmissaryOptions) -> Self {
        let platform = opts.platform.clone().unwrap_or_else(|| ppo_core::Platform::current().node_name().to_owned());
        let arch = opts.arch.clone().unwrap_or_else(|| ppo_core::node_arch().to_owned());
        let fetch: Arc<dyn Fetch> = opts.fetch.clone().unwrap_or_else(|| Arc::new(NodeLikeFetch));
        let probe = opts.probe.clone();
        EmissaryRecomp(Arc::new(Inner {
            opts,
            platform,
            arch,
            fetch: Mutex::new(fetch),
            probe: Mutex::new(probe),
            fields: Mutex::new(Fields::default()),
            lock: tokio::sync::Mutex::new(()),
        }))
    }

    fn f(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.0.fields.lock().unwrap()
    }

    fn log(&self, message: &str) {
        if let Some(log) = &self.0.opts.log {
            log(message);
        }
    }

    fn fetch_impl(&self) -> Arc<dyn Fetch> {
        self.0.fetch.lock().unwrap().clone()
    }

    pub fn root(&self) -> &str {
        &self.0.opts.root
    }

    /// This platform has releases and this computer's processor runs them.
    pub fn supported(&self) -> bool {
        asset_pattern(&self.0.platform, &self.0.arch).is_some() && self.0.opts.missing_cpu.is_empty()
    }

    /// Why it isn't supported: no release for this platform, or a processor the release can't run on.
    fn unsupported_status(&self) -> EmissaryStatus {
        if asset_pattern(&self.0.platform, &self.0.arch).is_none() {
            EmissaryStatus::Unavailable
        } else {
            EmissaryStatus::NeedsNewerCpu
        }
    }

    /// The runtime's settings, saves and logs.
    pub fn user_data(&self) -> String {
        join(&[self.root(), "UserData"])
    }

    /// The player's Config.toml interpolates its frames above 60 FPS (launch.rs `config_interpolates`): the game shows a
    /// frame late, so Match Offline plays a frame less of input delay in it. Read each time: the game's own menu
    /// changes it.
    pub async fn interpolates(&self) -> bool {
        let config = tokio::fs::read(join(&[&self.user_data(), "Config.toml"])).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        config_interpolates(&config)
    }

    /// The extracted disc (`sys/`, `files/`).
    pub fn game_folder(&self) -> String {
        join(&[self.root(), "game", "DATA"])
    }

    /// What the game reads (its `dvd_root`): the Settings disc image when it plays it in place, else game_folder.
    pub async fn game_root(&self) -> String {
        match self.read_json("game.json").await {
            Some(files) if files.image() => files.str("iso").unwrap_or_default().to_owned(),
            _ => self.game_folder(),
        }
    }

    fn file(&self, name: &str) -> String {
        join(&[self.root(), name])
    }

    fn version_dir(&self, version: &str) -> String {
        join(&[self.root(), "versions", version])
    }

    /// The program of the version that plays, or None.
    pub async fn engine(&self) -> Option<String> {
        let current = self.read_json("current.json").await?;
        let program = current.program().map_or_else(|| engine_relative_path(&self.0.platform), str::to_owned);
        let exe = join(&[&self.version_dir(current.version()), &program]);
        fsx::exists(&exe).await.then_some(exe)
    }

    /// Its game is open.
    pub fn is_running(&self) -> bool {
        self.f().running
    }

    /// A newer version is downloaded and waits for the game to close (staged.json).
    pub async fn staged_version(&self) -> Option<String> {
        self.read_json("staged.json").await.and_then(|s| s.str("version").map(str::to_owned))
    }

    /// Its game is open (or closed): nothing is removed or switched meanwhile; a staged version is switched to at close.
    pub fn set_running(&self, running: bool) {
        self.f().running = running;
        let this = self.clone();
        if running {
            tokio::spawn(async move { this.emit().await });
            return;
        }
        // Its state is sent after the switch (applyStaged's), not during it: state() reading current.json
        // while the switch replaced it made Windows refuse the rename (bug report #540).
        tokio::spawn(async move {
            if let Err(err) = this.apply_staged().await {
                this.log(&format!("EmissaryRecomp: could not switch versions: {}", err.to_js_string()));
                this.emit().await;
            }
        });
    }

    async fn read_json(&self, name: &str) -> Option<Record> {
        let bytes = tokio::fs::read(self.file(name)).await.ok()?;
        let parsed = ppo_settings::js_json::parse(&String::from_utf8_lossy(&bytes)).ok()?.to_plain();
        match parsed {
            Value::Object(m) if m.get("v").and_then(Value::as_f64) == Some(1.0) => Some(Record(m)),
            _ => None,
        }
    }

    async fn write_json(&self, name: &str, value: Option<&Map<String, Value>>) -> EmissaryResult<()> {
        let Some(value) = value else {
            return rm_force(&self.file(name)).await;
        };
        mkdir_p(self.root()).await?;
        let tmp = format!("{}.tmp", self.file(name));
        // (JSON.stringify(value, null, 2): numbers as JavaScript writes them.)
        write_file(&tmp, ppo_common::js_json::stringify_value_pretty(&Value::Object(value.clone()), 2) + "\n").await?;
        // Windows refuses to replace a file another program (or this launcher's own read of it) has open:
        // "EPERM: operation not permitted, rename current.json.tmp -> current.json" left a downloaded
        // version unswitched (bug report #540). Tried again for ~10 s.
        let log = |m: String| self.log(&format!("EmissaryRecomp: {m}"));
        move_tree(&tmp, self.file(name), MoveTreeOptions { tries: 15, delay_ms: 100.0, copy_fallback: false, log: Some(&log) }).await?;
        Ok(())
    }

    async fn emit(&self) {
        if let Some(on_change) = self.0.opts.on_change.clone() {
            on_change(self.state(false).await);
        }
    }

    fn emit_later(&self) {
        let this = self.clone();
        tokio::spawn(async move { this.emit().await });
    }

    /// The latest release for this computer (asked again after 10 minutes, or with `refresh`); None when unknown.
    pub async fn latest(&self, refresh: bool) -> Option<EmissaryRelease> {
        if !self.supported() {
            return None;
        }
        {
            let f = self.f();
            if f.release.is_some() && !refresh && now() - f.release_at < RELEASE_TTL_MS {
                return f.release.clone();
            }
        }
        let read = async {
            let mut release = self.read_release(self.0.opts.tag.as_deref()).await?;
            if release.manifest.is_none() {
                release.manifest = self.read_manifest(&release).await;
            }
            Ok::<_, EmissaryError>(release)
        };
        match read.await {
            Ok(release) => {
                let mut f = self.f();
                f.release = Some(release);
                f.release_at = now();
                f.release_error = None;
            }
            Err(err) => {
                let message = err.fetch_message();
                self.f().release_error = Some(message.clone());
                self.log(&format!("EmissaryRecomp: could not read the latest release ({message})"));
            }
        }
        self.f().release.clone()
    }

    /// The release `version` (the latest one when it is that one); None when GitHub doesn't say.
    async fn release_of(&self, version: &str) -> Option<EmissaryRelease> {
        let latest = self.latest(false).await;
        if latest.as_ref().is_some_and(|l| l.version == version) {
            return latest;
        }
        match self.read_release(Some(version)).await {
            Ok(r) => Some(r),
            Err(err) => {
                self.log(&format!("EmissaryRecomp {version}: could not read its release ({})", err.fetch_message()));
                None
            }
        }
    }

    /// `fetchRetrying(this.fetchImpl, url, init, onRetry)`, asked again after `delays_ms` while no answer comes.
    async fn fetch_retrying(&self, url: &str, init: FetchInit, log_retries: bool, delays_ms: &[f64]) -> EmissaryResult<Response> {
        let fetch = self.fetch_impl();
        let signal = init.signal.clone();
        fetch_retrying(
            || {
                let (fetch, url, init) = (fetch.clone(), url.to_owned(), init.clone());
                async move { fetch.fetch(url, init).await.map_err(EmissaryError::from) }
            },
            || signal.as_ref().is_some_and(AbortSignal::aborted),
            |err: &EmissaryError| {
                if log_retries {
                    self.log(&format!("EmissaryRecomp: no answer from GitHub, asking again ({})", err.fetch_message()));
                }
            },
            delays_ms,
        )
        .await
    }

    /// `await res.json()`.
    async fn json_of(res: &mut Response) -> EmissaryResult<Value> {
        let text = res.text().await?;
        Self::json_parse(&text)
    }

    /// `JSON.parse(text)`.
    fn json_parse(text: &str) -> EmissaryResult<Value> {
        ppo_settings::js_json::parse(text).map(|v| v.to_plain()).map_err(EmissaryError::syntax)
    }

    /// Release `tag` (the latest when None) from GitHub's API, or from github.com's pages when the
    /// API refuses or can't be reached. The API allows 60 calls an hour per address without a
    /// login: behind carrier-grade NAT many players share one address, and every launcher there
    /// was told HTTP 403 for hours and never updated (bug report #500, stuck on v0.7.12). And some
    /// networks never connect to api.github.com at all (bug report #823: every try timed out for
    /// three weeks while the launcher's own server answered).
    async fn read_release(&self, tag: Option<&str>) -> EmissaryResult<EmissaryRelease> {
        let url = match tag {
            Some(tag) => format!("{EMISSARY_API}/tags/{}", encode_uri_component(tag)),
            None => format!("{EMISSARY_API}/latest"),
        };
        let init = FetchInit { headers: vec![("Accept", "application/vnd.github+json".into()), ("User-Agent", USER_AGENT.into())], ..FetchInit::default() };
        let mut res = match self.fetch_retrying(&url, init, true, &NO_ANSWER_RETRY_MS).await {
            Ok(res) => res,
            Err(err) if err.is_no_answer() => {
                // Asked once each: the API's tries already waited for an answer.
                let unreachable = err.fetch_message();
                return match self.release_from_pages(tag, &[]).await {
                    Ok(release) => {
                        self.log(&format!("EmissaryRecomp: no answer from GitHub's API ({unreachable}); read {} from the release's manifest.json instead", release.version));
                        Ok(release)
                    }
                    Err(page) => Err(EmissaryError::emissary(format!("{unreachable}; the release page: {}", page.fetch_message()))),
                };
            }
            Err(err) => return Err(err),
        };
        if res.ok() {
            return parse_release(&Self::json_of(&mut res).await?, &self.0.platform, &self.0.arch);
        }
        let refused = format!("GitHub answered HTTP {}", res.status);
        match self.release_from_pages(tag, &NO_ANSWER_RETRY_MS).await {
            Ok(release) => {
                self.log(&format!("EmissaryRecomp: {refused} to its API; read {} from the release's manifest.json instead", release.version));
                Ok(release)
            }
            Err(err) => Err(EmissaryError::emissary(format!("{refused}; the release page: {}", err.fetch_message()))),
        }
    }

    /// Release `tag` (the latest when None) without GitHub's API: the latest tag from where
    /// github.com's latest-release page redirects, the downloads from the release's manifest.json
    /// (release_from_manifest). Neither counts against the API's limit.
    async fn release_from_pages(&self, wanted: Option<&str>, delays_ms: &[f64]) -> EmissaryResult<EmissaryRelease> {
        let headers = vec![("User-Agent", USER_AGENT.to_owned())];
        let tag = match wanted {
            Some(tag) => tag.to_owned(),
            None => {
                let init = FetchInit { method: Some("HEAD"), redirect_manual: true, headers: headers.clone(), signal: None };
                let res = self.fetch_retrying(EMISSARY_LATEST_PAGE, init, false, delays_ms).await?;
                let location = res.header("location");
                let where_ = location.unwrap_or_else(|| if res.ok() { res.url.clone() } else { String::new() });
                let to = if where_.is_empty() {
                    String::new()
                } else {
                    url::Url::parse(EMISSARY_LATEST_PAGE).unwrap().join(&where_).map(|u| u.to_string()).unwrap_or_default()
                };
                let found = match to.strip_prefix(TAG_PAGE_PREFIX) {
                    Some(rest) => decode_uri_component(rest).map_err(|m| EmissaryError { kind: Kind::Error, js: ppo_common::fetch_error::JsError::error(m), path: None })?,
                    None => String::new(),
                };
                if !is_tag(&found, 40) {
                    let shown = if where_.is_empty() { String::new() } else { format!(" ({})", js::slice(&where_, 0, Some(120))) };
                    return Err(EmissaryError::emissary(format!("HTTP {}, to no release{shown}", res.status)));
                }
                found
            }
        };
        let init = FetchInit { headers, ..FetchInit::default() };
        let mut res = self.fetch_retrying(&format!("{DOWNLOAD_PREFIX}{tag}/manifest.json"), init, false, delays_ms).await?;
        if !res.ok() {
            return Err(EmissaryError::emissary(format!("its manifest.json: HTTP {}", res.status)));
        }
        let text = res.text().await?;
        let json = if js::length(&text) <= MAX_MANIFEST_BYTES { Self::json_parse(&text)? } else { Value::Null };
        let manifest = parse_manifest(&json).filter(|m| m.version == tag);
        let Some(manifest) = manifest else {
            return Err(EmissaryError::emissary(format!("its manifest.json is not {tag}'s")));
        };
        let mut release = parse_release(&release_from_manifest(&tag, &json)?, &self.0.platform, &self.0.arch)?;
        release.manifest = Some(manifest);
        Ok(release)
    }

    /// A release's manifest.json (the same one again for the same release); None without one or when unreadable.
    async fn read_manifest(&self, release: &EmissaryRelease) -> Option<EmissaryManifest> {
        let url = release.manifest_url.clone()?;
        {
            let f = self.f();
            if let Some(known) = f.release.as_ref().filter(|r| r.version == release.version).and_then(|r| r.manifest.clone()) {
                return Some(known);
            }
        }
        let read = async {
            let init = FetchInit { headers: vec![("User-Agent", USER_AGENT.into())], ..FetchInit::default() };
            let mut res = self.fetch_impl().fetch(url, init).await?;
            let text = if res.ok() { res.text().await? } else { String::new() };
            let manifest = if js::length(&text) <= MAX_MANIFEST_BYTES { parse_manifest(&Self::json_parse(&text)?) } else { None };
            Ok::<_, EmissaryError>((manifest, res.status))
        };
        match read.await {
            Ok((manifest, status)) => {
                if manifest.is_none() {
                    self.log(&format!("EmissaryRecomp {}: its manifest.json could not be read (HTTP {status})", release.version));
                }
                manifest
            }
            Err(err) => {
                self.log(&format!("EmissaryRecomp {}: its manifest.json could not be read ({})", release.version, err.fetch_message()));
                None
            }
        }
    }

    /// The release can play with this launcher, as far as its manifest says (one without a manifest may).
    fn manifest_fits(release: &EmissaryRelease) -> bool {
        release.manifest.as_ref().is_none_or(|m| m.protocol == EMISSARY_PROTOCOL)
    }

    /// The extracted files (or the image played in place) are the Settings disc's.
    async fn game_files_current(&self, files: Option<&Record>) -> bool {
        let iso = (self.0.opts.iso_path)().filter(|i| !i.is_empty());
        let (Some(files), Some(iso)) = (files, iso) else { return false };
        if files.str("iso") != Some(iso.as_str()) {
            return false;
        }
        let Ok(stat) = ppo_common::fs_stat::metadata_async(&iso).await else { return false };
        if Some(stat.len() as f64) != files.0.get("size").and_then(Value::as_f64) || fsx::mtime_ms(&stat).trunc() != files.num("mtimeMs").trunc() {
            return false;
        }
        // The image plays in place only with a program that reads it (another version: extracted again).
        !files.image() || self.reads_images().await.is_some()
    }

    pub async fn state(&self, refresh: bool) -> EmissaryState {
        if refresh {
            self.latest(true).await;
        }
        let current = self.read_json("current.json").await;
        let program = match current {
            Some(c) if self.engine().await.is_some() => Some(c),
            _ => None,
        };
        let staged = self.read_json("staged.json").await;
        let files = self.read_json("game.json").await;
        let files_current = self.game_files_current(files.as_ref()).await;
        let disc_ready = (self.0.opts.iso_path)().is_some() && (self.0.opts.iso_valid)();
        let (latest, job, running, last_error, release_error) = {
            let f = self.f();
            (f.release.clone(), f.job.clone(), f.running, f.last_error.clone(), f.release_error.clone())
        };
        let newest = staged.as_ref().and_then(|s| s.str("version")).or_else(|| program.as_ref().and_then(|p| p.str("version")));
        // A latest release made for another launcher protocol is not an update for this launcher.
        let up_to_date = program.is_some() && latest.as_ref().is_none_or(|l| Some(l.version.as_str()) == newest || !Self::manifest_fits(l));

        let status = if !self.supported() {
            self.unsupported_status()
        } else if let Some(job) = &job {
            if job.phase == JobPhase::GameFiles {
                EmissaryStatus::PreparingFiles
            } else {
                EmissaryStatus::Downloading
            }
        } else if running {
            EmissaryStatus::Running
        } else if !disc_ready && !(program.is_some() && files_current) {
            EmissaryStatus::NeedsDisc
        } else if program.is_none() {
            EmissaryStatus::NotInstalled
        } else if !files_current {
            EmissaryStatus::NeedsFiles
        } else if !up_to_date {
            EmissaryStatus::UpdateAvailable
        } else {
            EmissaryStatus::Ready
        };
        let archive = latest.as_ref().map_or(0.0, |l| l.size);
        let disc_images = program.as_ref().and_then(|p| p.feature("discImages")) == Some(true);
        let files_bytes = files.as_ref().map(|f| f.num("bytes"));
        EmissaryState {
            status,
            folder: self.root().to_owned(),
            supported: self.supported(),
            installed: program.as_ref().map(|p| EmissaryInstalled {
                version: p.version().to_owned(),
                program_bytes: p.num("programBytes"),
                installed_at: p.str("installedAt").unwrap_or_default().to_owned(),
                plays_online: plays_online(Some(p)),
                brawl_online: p.manifest().and_then(|m| m.get("brawlOnline")).and_then(Value::as_str).map(str::to_owned),
                switches_games: p.feature("gameSwitch") == Some(true),
            }),
            game_files: files.as_ref().map(|f| EmissaryGameFiles { bytes: if f.image() { 0.0 } else { f.num("bytes") } }),
            game_files_current: files_current,
            disc_ready,
            latest_error: if latest.is_some() { None } else { release_error },
            latest,
            up_to_date,
            download_bytes: if up_to_date { 0.0 } else { archive },
            disk_bytes: (if program.is_some() { 0.0 } else { js::math_round(archive * UNPACK_FACTOR) })
                + (if files_current || disc_images { 0.0 } else { files_bytes.unwrap_or(GAME_FILES_BYTES) }),
            staged: staged.as_ref().and_then(|s| s.str("version")).map(str::to_owned),
            job,
            running,
            error: last_error,
            interpolates: if program.is_some() { self.interpolates().await } else { false },
        }
    }

    /// The program to start, or an error when it can't play yet (Play then uses Dolphin).
    pub async fn engine_for_play(&self) -> EmissaryResult<String> {
        let s = self.state(false).await;
        if s.status != EmissaryStatus::Ready && s.status != EmissaryStatus::UpdateAvailable {
            return Err(EmissaryError::emissary(format!("Emissary is not ready ({}).", s.status.as_str())));
        }
        let Some(exe) = self.engine().await else {
            return Err(EmissaryError::emissary("Emissary is not installed."));
        };
        if !plays_online(self.read_json("current.json").await.as_ref()) {
            let version = s.installed.as_ref().map_or("undefined", |i| i.version.as_str());
            return Err(EmissaryError::emissary(format!("Emissary {version} can't play online yet.")));
        }
        Ok(exe)
    }

    /// Play with EmissaryRecomp (manager._launchEmissary), the way the launcher's own update gates a
    /// Dolphin start (assertUpToDate): the latest release is asked for again when the
    /// last answer is older than a minute (waiting at most 5 s; offline, the installed release plays),
    /// a release downloaded while the game ran is switched to, and a newer one is downloaded now
    /// (`on_job`: its progress, for the Play button) before the game starts. Only ever before a start:
    /// a running game is never stopped for an update (it is staged and played next time, setup.rs).
    /// Resolves to the program to start, or to why Dolphin plays instead. `plus_family`: the game
    /// is a mod of Project+ (launchPlusFamilyDolphin), which only a release whose core names its build
    /// plays (EmissaryFeatures.plusFamily).
    /// Fails only when a staged version can't be switched to (applyStaged's error).
    pub async fn prepare_for_play(&self, on_job: Option<Arc<dyn Fn(&EmissaryJob) + Send + Sync>>, plus_family: bool) -> EmissaryResult<PlayPrepared> {
        if !self.supported() {
            return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::Status { status: self.unsupported_status() } });
        }
        let release_at = self.f().release_at;
        if now() - release_at > PLAY_CHECK_MAX_AGE_MS {
            // The check goes on past the wait (its answer is kept for later).
            let this = self.clone();
            let check = tokio::spawn(async move { this.latest(true).await });
            let _ = tokio::time::timeout(js::timeout_duration(PLAY_CHECK_TIMEOUT_MS), check).await;
        }
        // A download the auto-update started: Play waits for it, with its progress.
        self.f().on_job = on_job;
        let out = self.prepare_for_play_inner(plus_family).await;
        self.f().on_job = None;
        out
    }

    async fn prepare_for_play_inner(&self, plus_family: bool) -> EmissaryResult<PlayPrepared> {
        let installing = self.f().installing.clone();
        if let Some(installing) = installing {
            let _ = installing.await;
        }
        if !self.is_running() {
            self.apply_staged().await?;
            if let Err(err) = self.use_image_for_game().await {
                self.log(&format!("EmissaryRecomp: {}", err.to_js_string()));
            }
        }
        let mut s = self.state(false).await;
        if s.status == EmissaryStatus::NeedsDisc {
            if let Some(check) = self.0.opts.check_disc.clone() {
                check().await;
                s = self.state(false).await;
            }
        }
        if s.status == EmissaryStatus::NeedsFiles && !self.is_running() {
            // Another disc image chosen: a program that reads it in place plays it now (nothing to extract).
            if let Err(err) = self.use_image_for_game().await {
                self.log(&format!("EmissaryRecomp: {}", err.to_js_string()));
            }
            s = self.state(false).await;
        }
        if s.status == EmissaryStatus::UpdateAvailable {
            self.log(&format!(
                "EmissaryRecomp: {} is not the latest ({}): updating before playing",
                s.installed.as_ref().map_or("undefined", |i| i.version.as_str()),
                s.latest.as_ref().map_or("undefined", |l| l.version.as_str())
            ));
            match self.install().await {
                Ok(after) => s = after,
                Err(err) => {
                    let message = err.message().to_owned();
                    self.log(&format!("EmissaryRecomp: the update failed, Dolphin plays ({message})"));
                    return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::UpdateFailed { message } });
                }
            }
        }
        if s.status == EmissaryStatus::Ready {
            if let Err(err) = self.ensure_engine(true).await {
                let message = err.message().to_owned();
                self.log(&format!("EmissaryRecomp: its engine for this computer could not be downloaded, Dolphin plays ({message})"));
                return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::UpdateFailed { message } });
            }
            s = self.state(false).await;
        }
        if s.status != EmissaryStatus::Ready {
            return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::Status { status: s.status } });
        }
        let (Some(exe), Some(installed)) = (self.engine().await, s.installed.clone()) else {
            return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::Status { status: EmissaryStatus::NotInstalled } });
        };
        if !installed.plays_online {
            return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::NoOnline });
        }
        if plus_family && !self.plays_plus_family(&installed.version, &exe).await {
            self.log(&format!("EmissaryRecomp {}: its core can't name a mod's build to mm, Dolphin plays", installed.version));
            return Ok(PlayPrepared::Fallback { fallback: EmissaryFallback::NoMods });
        }
        let exe = self.program_to_start(&exe, &self.file(EMISSARY_PROGRAM_FOLDER)).await;
        Ok(PlayPrepared::Exe { exe, version: installed.version })
    }

    /// Whether the installed `version` (its program `exe`) plays mods of Project+: its record, else read once.
    async fn plays_plus_family(&self, version: &str, exe: &str) -> bool {
        let current = self.read_json("current.json").await;
        let mut plays = current.filter(|c| c.version() == version).and_then(|c| c.feature("plusFamily"));
        if plays.is_none() {
            plays = self.f().plus_family_feature.get(version).copied();
        }
        match plays {
            Some(p) => p,
            None => {
                let p = release_features(&dirname(exe)).await.plus_family;
                self.f().plus_family_feature.insert(version.to_owned(), p);
                p
            }
        }
    }

    /// The snapshot maker's portable root (EMISSARY_MAKER_FOLDER).
    pub fn maker_root(&self) -> String {
        join(&[self.root(), EMISSARY_MAKER_FOLDER])
    }

    /// The snapshot maker's settings, save and logs.
    pub fn maker_user_data(&self) -> String {
        join(&[&self.maker_root(), "UserData"])
    }

    /// A snapshot maker started (true) or ended (false).
    pub fn set_maker_running(&self, running: bool) {
        self.f().maker_running = running;
    }

    /// The program for a game switch snapshot maker (manager._makeEmissarySnapshot, docs/design/game-switch.md §4.7),
    /// or why none runs: the installed version as it is (never a download), when it plays online and makes snapshots
    /// unseen (EmissaryFeatures.snapshotMaker). Hard links in `snapshot-maker/` with a portable root of its own, as a
    /// replay's program has, so it never touches the open game's NAND, card or settings.
    pub async fn prepare_for_snapshot_maker(&self) -> EmissaryResult<Prepared> {
        if !self.supported() {
            return Ok(Prepared::why("it isn't made for this computer"));
        }
        if self.f().job.is_some() || self.f().installing.is_some() {
            return Ok(Prepared::why("it is being downloaded"));
        }
        let current = self.read_json("current.json").await;
        let exe = self.engine().await;
        let (Some(current), Some(exe)) = (current, exe) else {
            return Ok(Prepared::why("it isn't installed"));
        };
        if !self.game_files_current(self.read_json("game.json").await.as_ref()).await {
            return Ok(Prepared::why("its game files aren't the Settings disc's"));
        }
        let version = current.version().to_owned();
        if !plays_online(Some(&current)) {
            return Ok(Prepared::why(format!("{version} can't play online")));
        }
        if !self.has_feature(&current, &exe, "snapshotMaker").await {
            return Ok(Prepared::why(format!("{version} can't make game switch snapshots")));
        }
        if self.0.platform != "win32" && !self.has_feature(&current, &exe, "switchSnapshots").await {
            return Ok(Prepared::why(format!("{version} keeps no game switch snapshots on this computer")));
        }
        let version_dir = self.version_dir(&version);
        let program = node_path::relative(&version_dir, &exe);
        if let Some(need) = self.missing_engine(&version_dir, &program).await {
            return Ok(Prepared::why(format!("{version} has no {need} for this computer yet")));
        }
        mkdir_p(&self.maker_user_data()).await?;
        write_file(&join(&[&self.maker_root(), "portable.txt"]), PORTABLE_TEXT).await?;
        let linked = join(&[&self.maker_root(), EMISSARY_PROGRAM_FOLDER]);
        let done = self.link_stamp(&current, &dirname(&exe)).await;
        let in_use = self.f().maker_running;
        if !self.link_program(&version_dir, &linked, &done, in_use).await? {
            return Ok(Prepared::why(format!("{version} could not be linked for the snapshot maker")));
        }
        let maker_exe = join(&[&linked, &program]);
        if self.0.platform == "darwin" {
            if let Err(err) = background_app(&maker_exe).await {
                self.log(&format!("EmissaryRecomp: the snapshot maker's app keeps its Info.plist ({})", err.message()));
            }
        }
        Ok(Prepared::Exe { exe: maker_exe, version })
    }

    /// Whether the installed version's game switch snapshots hold the Brawl save by its bytes (EmissaryFeatures
    /// saveContent), so the launcher reckons the save the same way when it makes them (manager._snapshotInputs).
    pub async fn saves_by_content(&self) -> bool {
        let current = self.read_json("current.json").await;
        let exe = self.engine().await;
        let (Some(current), Some(exe)) = (current, exe) else { return false };
        self.has_feature(&current, &exe, "saveContent").await
    }

    /// Whether the installed release has `feature`: its record's, else its program's (read once per version).
    /// The installed release plays a card the game writes with the player's skins on it: what the game writes goes in
    /// the file the launcher's list of cards names, as Dolphin's does.
    pub async fn keeps_card_writes(&self, exe: &str) -> bool {
        match self.read_json("current.json").await {
            Some(current) => self.has_feature(&current, exe, "keepsCardWrites").await,
            None => false,
        }
    }

    /// See [`EmissaryFeatures::card_in_place`].
    pub async fn card_in_place(&self, exe: &str) -> bool {
        match self.read_json("current.json").await {
            Some(current) => self.has_feature(&current, exe, "cardInPlace").await,
            None => false,
        }
    }

    async fn has_feature(&self, current: &Record, exe: &str, feature: &str) -> bool {
        if let Some(recorded) = current.feature(feature) {
            return recorded;
        }
        let scan = {
            let mut f = self.f();
            f.scanned_features
                .entry(current.version().to_owned())
                .or_insert_with(|| {
                    let dir = dirname(exe);
                    let scan: BoxFuture<'static, EmissaryFeatures> = Box::pin(async move { release_features(&dir).await });
                    scan.shared()
                })
                .clone()
        };
        scan.await.get(feature)
    }

    /// The playback program's portable root (EMISSARY_PLAYBACK_FOLDER).
    pub fn playback_root(&self) -> String {
        self.playback_root_named(EMISSARY_PLAYBACK_FOLDER)
    }

    /// The playback program's settings, saves and logs.
    pub fn playback_user_data(&self) -> String {
        self.playback_user_data_named(EMISSARY_PLAYBACK_FOLDER)
    }

    /// A playback program's portable root: `playback`, or a Multiview cell's (EMISSARY_MULTIVIEW_FOLDERS).
    pub fn playback_root_named(&self, name: &str) -> String {
        join(&[self.root(), name])
    }

    pub fn playback_user_data_named(&self, name: &str) -> String {
        join(&[&self.playback_root_named(name), "UserData"])
    }

    /// Every playback program's UserData (the replays' and Multiview's cells').
    pub fn every_playback_user_data(&self) -> Vec<String> {
        std::iter::once(EMISSARY_PLAYBACK_FOLDER)
            .chain(EMISSARY_MULTIVIEW_FOLDERS)
            .map(|name| self.playback_user_data_named(name))
            .collect()
    }

    /// A replay or spectated game plays in it (true), or one closed (false): not removed or relinked meanwhile.
    pub fn set_playback_running(&self, running: bool) {
        let mut f = self.f();
        f.playback_running = if running { f.playback_running + 1 } else { f.playback_running.saturating_sub(1) };
    }

    /// The program for a replay, highlights or a spectated game when Play plays with EmissaryRecomp
    /// (manager._launchPlaybackDolphin), or why the playback Dolphin plays instead. The installed
    /// version, never a download first (a replay doesn't wait for one; Play updates it), and also while
    /// Play's game is open: it runs from `playback/` (hard links of that version's files, with a
    /// portable root of its own), so two of them never share a UserData.
    pub async fn prepare_for_playback(&self, plus_family: bool) -> EmissaryResult<Prepared> {
        self.prepare_for_playback_in(plus_family, EMISSARY_PLAYBACK_FOLDER).await
    }

    /// prepare_for_playback into the portable root `name` (`playback`, or a Multiview cell's).
    pub async fn prepare_for_playback_in(&self, plus_family: bool, name: &str) -> EmissaryResult<Prepared> {
        if !self.supported() {
            let missing = &self.0.opts.missing_cpu;
            return Ok(Prepared::why(if missing.is_empty() {
                "it isn't made for this computer".to_owned()
            } else {
                format!("this computer's processor lacks {}", missing.join(", "))
            }));
        }
        if self.f().job.as_ref().is_some_and(|j| j.phase == JobPhase::GameFiles) {
            return Ok(Prepared::why("its game files are being prepared"));
        }
        let current = self.read_json("current.json").await;
        let exe = self.engine().await;
        let (Some(current), Some(exe)) = (current, exe) else {
            return Ok(Prepared::why("it isn't installed"));
        };
        if !self.game_files_current(self.read_json("game.json").await.as_ref()).await {
            return Ok(Prepared::why("its game files aren't the Settings disc's"));
        }
        let version = current.version().to_owned();
        if !plays_online(Some(&current)) {
            return Ok(Prepared::why(format!("{version} can't play online")));
        }
        let program_dir = dirname(&exe);
        let mut playback = current.feature("playback");
        if playback.is_none() {
            playback = self.f().playback_feature.get(&version).copied();
        }
        let playback = match playback {
            Some(p) => p,
            None => {
                // Records from before the switch was read: read now, once.
                let p = release_features(&program_dir).await.playback;
                self.f().playback_feature.insert(version.clone(), p);
                p
            }
        };
        if !playback {
            return Ok(Prepared::why(format!("{version} can't play replays")));
        }
        if plus_family && !self.plays_plus_family(&version, &exe).await {
            return Ok(Prepared::why(format!("{version} can't play mods of Project+")));
        }
        // Not waited for either: the cell plays in Dolphin, which places it, until Play (or Update) brings a newer one.
        if EMISSARY_MULTIVIEW_FOLDERS.contains(&name) && !self.has_feature(&current, &exe, "multiview").await {
            return Ok(Prepared::why(format!("{version} can't play a Multiview cell (it opens a framed window there)")));
        }
        let version_dir = self.version_dir(&version);
        let program = node_path::relative(&version_dir, &exe);
        if let Some(need) = self.missing_engine(&version_dir, &program).await {
            // Not waited for (Play downloads it before its start): this time the playback Dolphin plays.
            let idle = { let f = self.f(); f.job.is_none() && f.installing.is_none() };
            if need == OLD_CPU_ENGINE && idle {
                let this = self.clone();
                tokio::spawn(async move {
                    let _ = this.ensure_engine(false).await;
                });
            }
            return Ok(Prepared::why(format!("{version} has no {need} for this computer yet")));
        }
        let root = self.playback_root_named(name);
        mkdir_p(&self.playback_user_data_named(name)).await?;
        write_file(&join(&[&root, "portable.txt"]), PORTABLE_TEXT).await?;
        let done = self.link_stamp(&current, &dirname(&exe)).await;
        let mut linked = join(&[&root, EMISSARY_PROGRAM_FOLDER]);
        let mut fallback: Option<String> = None;
        let in_use = self.f().playback_running > 0;
        if !self.link_program(&version_dir, &linked, &done, in_use).await? {
            // A replay of the version before still plays from it: this version's own folder this time.
            fallback = Some(version.clone());
            linked = join(&[&root, "versions", &version]);
            if !self.link_program(&version_dir, &linked, &done, true).await? {
                return Ok(Prepared::why(format!("{version} could not be linked for replays (its folder is in use)")));
            }
        }
        // The versions' own folders of before, once no replay plays (one may play from them).
        let versions = join(&[&root, "versions"]);
        for name in read_dir_names(&versions).await.unwrap_or_default() {
            if Some(&name) != fallback.as_ref() && self.f().playback_running == 0 {
                let _ = remove_tree(join(&[&versions, &name])).await;
            }
        }
        Ok(Prepared::Exe { exe: join(&[&linked, &program]), version })
    }

    /// What a linked program folder was linked from: the version, its install and its engines.
    async fn link_stamp(&self, current: &Record, program_dir: &str) -> String {
        // (The same version installed again is new files, and an engine added since is one more: linked again.)
        static ENGINE: OnceLock<Regex> = OnceLock::new();
        let mut engines: Vec<String> = read_dir_names(program_dir).await.unwrap_or_default().into_iter().filter(|n| re(&ENGINE, r"(?i)^engine_[^\n\r\u2028\u2029]*\.dll$").is_match(n)).collect();
        engines.sort_by(|a, b| js::compare(a, b));
        let installed_at = match current.0.get("installedAt") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) => "null".into(),
            None => String::new(),
            Some(other) => other.to_string(),
        };
        let mut parts = vec![current.version().to_owned(), installed_at];
        parts.extend(engines);
        parts.join(" ")
    }

    /// `dest` holds `version_dir`'s files as hard links (link_tree), linked from `done` (link_stamp);
    /// false when it can't be made so now. The game starts from the same folder whatever its version:
    /// Windows keeps a program's volume in its mixer by the program's path, so a folder of its own
    /// per version started every update at full volume again (Windows' stored per-app volume was reset
    /// on every update, staging or prod).
    /// Never relinked while a game may run from it (`in_use` and it exists: false, nothing touched;
    /// Windows renames a folder whose program runs, and deleting its files would pull them from under
    /// the game), and otherwise linked beside it and swapped in by renames, so it is always whole.
    async fn link_program(&self, version_dir: &str, dest: &str, done: &str, in_use: bool) -> EmissaryResult<bool> {
        let marker = tokio::fs::read(join(&[dest, MIRROR_DONE])).await.ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        if marker.as_deref() == Some(done) {
            return Ok(true);
        }
        if in_use && fsx::exists(dest).await {
            return Ok(false);
        }
        let next = format!("{dest}.partial");
        let old = format!("{dest}.old");
        remove_tree(&next).await?;
        let _ = remove_tree_with(&old, RemoveTreeOptions { tries: 2, ..RemoveTreeOptions::default() }).await;
        link_tree(version_dir, &next).await?;
        write_file(&join(&[&next, MIRROR_DONE]), done).await?;
        let swapped = async {
            if fsx::exists(dest).await {
                ppo_common::node_fs::rename(dest, &old).await.map_err(EmissaryError::from)?;
            }
            ppo_common::node_fs::rename(&next, dest).await.map_err(EmissaryError::from)
        };
        if let Err(err) = swapped.await {
            self.log(&format!("EmissaryRecomp: could not link {version_dir} into {dest} ({})", err.message()));
            let _ = remove_tree(&next).await;
            return Ok(false);
        }
        let _ = remove_tree_with(&old, RemoveTreeOptions { tries: 2, ..RemoveTreeOptions::default() }).await;
        self.log(&format!("EmissaryRecomp: {} linked into {dest}", basename(version_dir)));
        Ok(true)
    }

    /// The program to start for Play: `exe` (in its version folder) as linked into `dest`
    /// (link_program), or `exe` itself when that can't be done now.
    async fn program_to_start(&self, exe: &str, dest: &str) -> String {
        let Some(current) = self.read_json("current.json").await else {
            return exe.to_owned();
        };
        let version_dir = self.version_dir(current.version());
        let done = self.link_stamp(&current, &dirname(exe)).await;
        let running = self.is_running();
        match self.link_program(&version_dir, dest, &done, running).await {
            Ok(true) => join(&[dest, &node_path::relative(&version_dir, exe)]),
            Ok(false) => exe.to_owned(),
            Err(err) => {
                self.log(&format!("EmissaryRecomp: could not link {version_dir} into {dest} ({})", err.message()));
                exe.to_owned()
            }
        }
    }

    /// Stops the job that runs.
    pub fn cancel(&self) {
        if let Some(abort) = self.f().abort.clone() {
            abort.abort();
        }
    }

    /// Brings everything up to date: the latest release when it is newer than the installed one (into
    /// staged.json while the game is open), then the disc's files when they are not the Settings
    /// disc's.
    pub async fn install(&self) -> EmissaryResult<EmissaryState> {
        if !self.supported() {
            let missing = &self.0.opts.missing_cpu;
            return Err(EmissaryError::emissary(if missing.is_empty() {
                "Emissary has no release for this computer yet.".to_owned()
            } else {
                format!("Emissary can't run on this computer's processor (it lacks {}).", missing.join(", "))
            }));
        }
        let run = {
            let mut f = self.f();
            if f.job.is_some() || f.installing.is_some() {
                return Err(EmissaryError::emissary("Emissary is already being downloaded."));
            }
            let this = self.clone();
            let task = tokio::spawn(async move { this.install_job().await });
            let run: BoxFuture<'static, EmissaryResult<EmissaryState>> = Box::pin(task.map(|r| r.expect("the install's task")));
            let run = run.shared();
            f.installing = Some(run.clone());
            run
        };
        let out = run.await;
        self.f().installing = None;
        out
    }

    async fn install_job(&self) -> EmissaryResult<EmissaryState> {
        let abort = AbortController::new();
        {
            let mut f = self.f();
            f.abort = Some(abort.clone());
            f.last_error = None;
        }
        let result = {
            let _guard = self.0.lock.lock().await;
            self.install_inner(abort.signal()).await
        };
        if let Err(err) = &result {
            self.note_failure(err);
        }
        let _ = remove_tree_with(self.file("download"), RemoveTreeOptions { tries: 4, delay_ms: 100.0 }).await;
        {
            let mut f = self.f();
            f.job = None;
            f.abort = None;
        }
        self.emit().await;
        result?;
        Ok(self.state(false).await)
    }

    fn note_failure(&self, err: &EmissaryError) {
        if err.is_cancelled() {
            self.log("EmissaryRecomp: cancelled");
        } else {
            let message = err.message().to_owned();
            self.f().last_error = Some(message.clone());
            self.log(&format!("EmissaryRecomp: {message}"));
        }
    }

    fn set_job(&self, job: Option<EmissaryJob>) {
        let on_job = {
            let mut f = self.f();
            f.job = job.clone();
            f.on_job.clone()
        };
        if let (Some(job), Some(on_job)) = (job, on_job) {
            on_job(&job);
        }
        self.emit_later();
    }

    async fn install_inner(&self, signal: AbortSignal) -> EmissaryResult<()> {
        let current = self.read_json("current.json").await;
        let staged = self.read_json("staged.json").await;
        let have = match staged.as_ref().and_then(|s| s.str("version")) {
            Some(v) => Some(v.to_owned()),
            None if self.engine().await.is_some() => current.as_ref().and_then(|c| c.str("version")).map(str::to_owned),
            None => None,
        };
        let release = self.latest(true).await;
        if release.is_none() && have.is_none() {
            let why = self.f().release_error.clone().unwrap_or_else(|| "no answer".into());
            return Err(EmissaryError::emissary(format!("Could not reach GitHub to download Emissary ({why}).")));
        }
        // A release for another launcher protocol doesn't replace one that plays (it is installed when
        // there is none: the card then says it can't play online).
        if let Some(release) = release {
            if Some(&release.version) != have.as_ref() && (have.is_none() || Self::manifest_fits(&release)) {
                let kind = if have.is_some() { JobKind::Update } else { JobKind::Install };
                self.install_release(&release, kind, &signal).await?;
            }
        }
        if signal.aborted() {
            return Err(EmissaryError::cancelled());
        }
        let iso_ok = (self.0.opts.iso_valid)() && (self.0.opts.iso_path)().is_some_and(|i| !i.is_empty());
        if !iso_ok {
            if !self.game_files_current(self.read_json("game.json").await.as_ref()).await {
                return Err(EmissaryError::emissary("Choose your Brawl disc image in Settings > Game first."));
            }
            return Ok(());
        }
        if !self.game_files_current(self.read_json("game.json").await.as_ref()).await {
            if self.is_running() {
                return Err(EmissaryError::emissary("Close Emissary first: it plays the game files being replaced."));
            }
            self.prepare_game_files(&signal).await
        } else {
            // Extracted by a release before disc images: the new one plays the image and the copy goes.
            self.use_image_for_game_inner(Some(&signal)).await.map(|_| ())
        }
    }

    /// The version that plays reads disc images in place (EmissaryFeatures.discImages).
    async fn reads_images(&self) -> Option<String> {
        let current = self.read_json("current.json").await?;
        let exe = self.engine().await?;
        let mut reads = current.feature("discImages");
        if reads.is_none() {
            reads = self.f().disc_images_feature.get(current.version()).copied();
        }
        let reads = match reads {
            Some(r) => r,
            None => {
                // Records from before the switch was read: read now, once.
                let r = release_features(&dirname(&exe)).await.disc_images;
                self.f().disc_images_feature.insert(current.version().to_owned(), r);
                r
            }
        };
        reads.then_some(exe)
    }

    /// The Settings disc image plays in place when the program reads it (`--probe-disc`): game.json
    /// says so, and an extracted copy (about 7 GB, from before or from an image it couldn't read) is
    /// removed once nothing plays from it. Resolves to whether the image plays.
    pub async fn use_image_for_game(&self) -> EmissaryResult<bool> {
        if self.f().job.is_some() {
            return Ok(false);
        }
        let _guard = self.0.lock.lock().await;
        self.use_image_for_game_inner(None).await
    }

    async fn use_image_for_game_inner(&self, signal: Option<&AbortSignal>) -> EmissaryResult<bool> {
        let iso = (self.0.opts.iso_path)();
        let files = self.read_json("game.json").await;
        if let Some(files) = files.as_ref().filter(|f| f.image()) {
            if self.game_files_current(Some(files)).await {
                self.remove_extracted_game().await;
                return Ok(true);
            }
        }
        let Some(iso) = iso.filter(|i| !i.is_empty() && (self.0.opts.iso_valid)()) else {
            return Ok(false);
        };
        let exe = self.reads_images().await;
        let stat = ppo_common::fs_stat::metadata_async(&iso).await.ok();
        let (Some(exe), Some(stat)) = (exe, stat) else {
            return Ok(false);
        };
        let mtime = fsx::mtime_ms(&stat);
        let key = format!("{exe}|{iso}|{}|{}", stat.len(), js::number_to_string(mtime));
        if self.f().probe_refused.contains(&key) {
            return Ok(false);
        }
        let probe = self.0.probe.lock().unwrap().clone().unwrap_or_else(default_probe);
        let probed = probe(exe.clone(), iso.clone(), signal.cloned()).await;
        if probed.code != Some(0) {
            // Only an answer counts: a program that didn't start or was stopped is asked again next time.
            if probed.code.is_some() && !signal.is_some_and(AbortSignal::aborted) {
                self.f().probe_refused.insert(key);
            }
            let why = if probed.line.is_empty() { format!("exit {}", probed.code.map_or("null".to_owned(), |c| c.to_string())) } else { probed.line.clone() };
            self.log(&format!("EmissaryRecomp: it can't read {iso} in place ({why}): it plays extracted files"));
            return Ok(false);
        }
        let mut record = Map::new();
        record.insert("v".into(), 1.into());
        record.insert("iso".into(), iso.clone().into());
        record.insert("size".into(), stat.len().into());
        record.insert("mtimeMs".into(), js_number::value(mtime));
        record.insert("bytes".into(), 0.into());
        record.insert("extractedAt".into(), iso_now().into());
        record.insert("image".into(), true.into());
        self.write_json("game.json", Some(&record)).await?;
        self.log(&format!("EmissaryRecomp: plays {iso} in place ({})", probed.line));
        self.remove_extracted_game().await;
        self.emit().await;
        Ok(true)
    }

    /// game/ (and a game.partial/ left by a cancelled extraction), unless a game or a replay plays from it.
    async fn remove_extracted_game(&self) {
        {
            let f = self.f();
            if f.running || f.playback_running > 0 {
                return;
            }
        }
        for dir in [join(&[self.root(), "game"]), join(&[self.root(), "game.partial"])] {
            if fsx::exists(&dir).await {
                match remove_tree(&dir).await {
                    Ok(()) => self.log(&format!("EmissaryRecomp: removed the extracted game files {dir} (the disc image plays in place)")),
                    Err(err) => self.log(&format!("EmissaryRecomp: could not remove {dir} yet: {}", err.message)),
                }
            }
        }
    }

    /// A download's bytes, into the job that runs (throttled).
    fn job_progress(&self) -> impl FnMut(u64, u64) -> Result<(), ()> + Send + 'static {
        let this = self.clone();
        ppo_common::copy_file::throttle_progress(
            move |c, t| {
                let (job, on_job) = {
                    let mut f = this.f();
                    let Some(job) = f.job.as_mut() else { return Ok(()) };
                    job.current = c as f64;
                    job.total = t as f64;
                    (job.clone(), f.on_job.clone())
                };
                if let Some(on_job) = on_job {
                    on_job(&job);
                }
                this.emit_later();
                Ok(())
            },
            150.0,
            js::date_now,
        )
    }

    async fn install_release(&self, release: &EmissaryRelease, kind: JobKind, signal: &AbortSignal) -> EmissaryResult<()> {
        let mut report = self.job_progress();
        self.set_job(Some(EmissaryJob { kind, phase: JobPhase::Download, current: 0.0, total: release.size }));
        mkdir_p(self.root()).await?;
        ppo_dolphin_install::disk_space::ensure_free_space(self.root(), release.size + js::math_round(release.size * UNPACK_FACTOR), "Emissary", None).await?;
        let archive = self.download(&release.asset(), signal, &mut report).await?;
        if signal.aborted() {
            return Err(EmissaryError::cancelled());
        }

        self.set_job(Some(EmissaryJob { kind, phase: JobPhase::Unpack, current: 0.0, total: 0.0 }));
        let dest = self.version_dir(&release.version);
        let partial = format!("{dest}.partial");
        remove_tree(&partial).await?;
        mkdir_p(&partial).await?;
        let mut program = wii_compiled_relative_path(&self.0.platform);
        let unpacked: EmissaryResult<()> = async {
            let unpack = self.0.opts.unpack.clone().unwrap_or_else(default_unpack);
            unpack(archive.clone(), partial.clone(), signal.clone()).await?;
            if signal.aborted() {
                return Err(EmissaryError::cancelled());
            }
            let Some((top, found)) = find_program_root(&partial, &self.0.platform).await? else {
                return Err(EmissaryError::emissary(format!("Emissary {}'s download has no {}.", release.version, wii_compiled_relative_path(&self.0.platform))));
            };
            program = found;
            // The engine this computer needs, before the version is one that plays (missing_engine).
            match self.missing_engine(&top, &program).await {
                Some(engine) if engine == OLD_CPU_ENGINE => {
                    self.add_engine(release, &engine, &dirname(&join(&[&top, &program])), kind, signal).await?;
                    self.set_job(Some(EmissaryJob { kind, phase: JobPhase::Unpack, current: 0.0, total: 0.0 }));
                }
                Some(engine) => return Err(EmissaryError::emissary(format!("Emissary {}'s download has no {engine}.", release.version))),
                None => {}
            }
            // Only the game: the upstream launcher would update files under us, and the release's own
            // portable.txt and UserData would hide ours above it.
            for name in ["Brawl Recompiled.exe", "Brawl Recompiled"] {
                rm_force(&join(&[&top, name])).await?;
            }
            for dir in [dirname(&join(&[&top, &program])), top.clone()] {
                rm_force(&join(&[&dir, "portable.txt"])).await?;
                remove_tree(join(&[&dir, "UserData"])).await?;
            }
            remove_tree(&dest).await?;
            // An antivirus scanning the new program holds the folder for a while (EPERM on Windows).
            let log = |m: String| self.log(&format!("EmissaryRecomp: {m}"));
            move_tree(&top, &dest, MoveTreeOptions { copy_fallback: true, log: Some(&log), ..MoveTreeOptions::default() }).await?;
            Ok(())
        }
        .await;
        let _ = remove_tree(&partial).await;
        if let Err(err) = unpacked {
            return Err(as_disk_space_error(err, self.root(), "Emissary", None).await);
        }
        if self.0.platform != "win32" {
            chmod_755(&join(&[&dest, &program])).await?;
        }
        self.ensure_portable_root().await?;
        if let Some(m) = release.manifest.as_ref().filter(|m| m.version != release.version) {
            self.log(&format!("EmissaryRecomp {}: its manifest says version {}", release.version, m.version));
        }
        let features = release_features(&dirname(&join(&[&dest, &program]))).await;
        let mut record = Map::new();
        record.insert("v".into(), 1.into());
        record.insert("version".into(), release.version.clone().into());
        record.insert("programBytes".into(), js_number::value(folder_bytes(&dest).await));
        record.insert("installedAt".into(), iso_now().into());
        record.insert("features".into(), features.to_value());
        record.insert("program".into(), program.clone().into());
        if let Some(m) = &release.manifest {
            record.insert("manifest".into(), serde_json::to_value(m).unwrap());
        }
        self.log(&format!(
            "EmissaryRecomp {}: {program}, read-only card {}, Brawl Online core {}, playback {}, mods of Project+ {}, game switch {}{}",
            release.version,
            features.read_only_card,
            features.core,
            features.playback,
            features.plus_family,
            features.game_switch,
            match &release.manifest {
                Some(m) => format!(", built from Brawl Online {}, protocol {}", m.brawl_online, js::number_to_string(m.protocol)),
                None => ", no manifest".into(),
            }
        ));
        if self.is_running() {
            self.write_json("staged.json", Some(&record)).await?;
            self.log(&format!("EmissaryRecomp {} downloaded; it plays once the game is closed", release.version));
        } else {
            self.switch_to(&Record(record)).await?;
        }
        Ok(())
    }

    /// The engine file the program `program` in `dir` needs on this computer and lacks, or None.
    /// Asked of its loader (ask_engine: `WiiCompiled.exe --engine`, the check that picks the engine at
    /// every start) and remembered only while the launcher runs, so an install moved to another
    /// computer is checked there. Only Windows loaders that answer it are asked (an older one would
    /// start the game; its release holds both engines). No answer: the older CPUs' engine, when it
    /// isn't there (a needless download never stops a start; a missing engine would).
    async fn missing_engine(&self, dir: &str, program: &str) -> Option<String> {
        if self.0.platform != "win32" || basename(program).to_lowercase() != "wiicompiled.exe" {
            return None;
        }
        let exe = join(&[dir, program]);
        if !file_holds(&exe, &[ENGINE_QUERY]).await[0] {
            return None;
        }
        let known = self.f().engine_answer.clone();
        let answer = match known {
            Some(a) => Some(a),
            None => {
                let ask = self.0.opts.ask_engine.clone().unwrap_or_else(default_ask_engine);
                let answer = ask(exe.clone()).await;
                self.f().engine_answer = answer.clone();
                self.log(&match &answer {
                    Some(a) => format!("EmissaryRecomp: this computer plays with {a}"),
                    None => format!("EmissaryRecomp: {exe} {ENGINE_QUERY} gave no answer: {OLD_CPU_ENGINE} is fetched when missing"),
                });
                answer
            }
        };
        let need = answer.unwrap_or_else(|| OLD_CPU_ENGINE.to_owned());
        if fsx::exists(join(&[&dirname(&exe), &need])).await {
            None
        } else {
            Some(need)
        }
    }

    /// Downloads `name` (the older CPUs' engine) from `release`'s -Windows-OldCPU.zip into `program_dir`.
    async fn add_engine(&self, release: &EmissaryRelease, name: &str, program_dir: &str, kind: JobKind, signal: &AbortSignal) -> EmissaryResult<()> {
        let asset = if name == OLD_CPU_ENGINE { release.old_cpu.clone() } else { None };
        let Some(asset) = asset else {
            return Err(EmissaryError::emissary(format!("Emissary {} has no download for this computer.", release.version)));
        };
        self.log(&format!("EmissaryRecomp {}: this computer needs {name}, downloading {}", release.version, asset.asset_name));
        self.set_job(Some(EmissaryJob { kind, phase: JobPhase::Download, current: 0.0, total: asset.size }));
        // The DLL is about 3 times its archive.
        ppo_dolphin_install::disk_space::ensure_free_space(self.root(), asset.size * 4.0, "Emissary", None).await?;
        let mut report = self.job_progress();
        let archive = self.download(&asset, signal, &mut report).await?;
        if signal.aborted() {
            return Err(EmissaryError::cancelled());
        }
        self.set_job(Some(EmissaryJob { kind, phase: JobPhase::Unpack, current: 0.0, total: 0.0 }));
        let unpacked = join(&[&self.file("download"), "engine"]);
        let dest = join(&[program_dir, name]);
        remove_tree(&unpacked).await?;
        mkdir_p(&unpacked).await?;
        let added: EmissaryResult<()> = async {
            let unpack = self.0.opts.unpack.clone().unwrap_or_else(default_unpack);
            unpack(archive.clone(), unpacked.clone(), signal.clone()).await?;
            if signal.aborted() {
                return Err(EmissaryError::cancelled());
            }
            // At the archive's top, or in its one top folder (EmissaryRecomp/).
            let tops = read_dir_names(&unpacked).await.unwrap_or_default();
            let mut candidates = vec![join(&[&unpacked, name])];
            candidates.extend(tops.iter().map(|t| join(&[&unpacked, t, name])));
            let mut found = None;
            for candidate in candidates {
                if ppo_common::fs_stat::metadata_async(&candidate).await.is_ok_and(|m| m.is_file()) {
                    found = Some(candidate);
                    break;
                }
            }
            let Some(found) = found else {
                return Err(EmissaryError::emissary(format!("Emissary {}'s download has no {name}.", release.version)));
            };
            let part = format!("{dest}.partial");
            ppo_common::node_fs::copy_file(&found, &part, 0).await.map_err(EmissaryError::from)?;
            ppo_common::node_fs::rename(&part, &dest).await.map_err(EmissaryError::from)?;
            Ok(())
        }
        .await;
        if let Err(err) = added {
            let _ = rm_force(&format!("{dest}.partial")).await;
            let _ = remove_tree(&unpacked).await;
            return Err(as_disk_space_error(err, self.root(), "Emissary", None).await);
        }
        let _ = remove_tree(&unpacked).await;
        self.log(&format!("EmissaryRecomp {}: {name} added", release.version));
        Ok(())
    }

    /// The installed version has the engine this computer needs (missing_engine): the older CPUs'
    /// engine is downloaded into it now when it hasn't (Play waits for it like an install); a version
    /// without its main engine is installed again (`reinstall`, Play only). Fails when that can't be
    /// done.
    fn ensure_engine(&self, reinstall: bool) -> BoxFuture<'static, EmissaryResult<()>> {
        let this = self.clone();
        Box::pin(async move { this.ensure_engine_inner(reinstall).await })
    }

    async fn ensure_engine_inner(&self, reinstall: bool) -> EmissaryResult<()> {
        let Some(current) = self.read_json("current.json").await else { return Ok(()) };
        let Some(program) = current.program().filter(|p| !p.is_empty()).map(str::to_owned) else { return Ok(()) };
        let version = current.version().to_owned();
        let version_dir = self.version_dir(&version);
        let Some(need) = self.missing_engine(&version_dir, &program).await else { return Ok(()) };
        if need != OLD_CPU_ENGINE {
            if !reinstall {
                return Err(EmissaryError::emissary(format!("Emissary {version} has no {need}.")));
            }
            self.log(&format!("EmissaryRecomp {version} has no {need}: installing it again"));
            self.write_json("current.json", None).await?;
            self.install().await?;
            return Ok(());
        }
        let run = {
            let mut f = self.f();
            if f.job.is_some() || f.installing.is_some() {
                return Err(EmissaryError::emissary("Emissary is already being downloaded."));
            }
            let this = self.clone();
            let task = tokio::spawn(async move {
                let abort = AbortController::new();
                {
                    let mut f = this.f();
                    f.abort = Some(abort.clone());
                    f.last_error = None;
                }
                let result: EmissaryResult<()> = async {
                    let _guard = this.0.lock.lock().await;
                    let Some(release) = this.release_of(&version).await else {
                        let why = this.f().release_error.clone().unwrap_or_else(|| "no answer".into());
                        return Err(EmissaryError::emissary(format!("Could not reach GitHub to download Emissary ({why}).")));
                    };
                    this.add_engine(&release, &need, &dirname(&join(&[&version_dir, &program])), JobKind::Update, &abort.signal()).await
                }
                .await;
                if let Err(err) = &result {
                    this.note_failure(err);
                }
                let _ = remove_tree_with(this.file("download"), RemoveTreeOptions { tries: 4, delay_ms: 100.0 }).await;
                {
                    let mut f = this.f();
                    f.job = None;
                    f.abort = None;
                }
                this.emit().await;
                result?;
                Ok(this.state(false).await)
            });
            let run: BoxFuture<'static, EmissaryResult<EmissaryState>> = Box::pin(task.map(|r| r.expect("the engine's task")));
            let run = run.shared();
            f.installing = Some(run.clone());
            run
        };
        let out = run.await;
        self.f().installing = None;
        out.map(|_| ())
    }

    /// Makes `record` the version that plays and deletes the others.
    async fn switch_to(&self, record: &Record) -> EmissaryResult<()> {
        let before = self.read_json("current.json").await;
        self.write_json("current.json", Some(&record.0)).await?;
        self.write_json("staged.json", None).await?;
        let versions = join(&[self.root(), "versions"]);
        for name in read_dir_names(&versions).await.unwrap_or_default() {
            if name != record.version() {
                let _ = remove_tree(join(&[&versions, &name])).await;
            }
        }
        let what = match before {
            Some(b) if b.version() != record.version() => format!("replaced {}", b.version()),
            _ => "installed".into(),
        };
        self.log(&format!("EmissaryRecomp {} {what}", record.version()));
        Ok(())
    }

    async fn apply_staged(&self) -> EmissaryResult<()> {
        {
            let _guard = self.0.lock.lock().await;
            if let Some(staged) = self.read_json("staged.json").await {
                if !self.is_running() {
                    self.switch_to(&staged).await?;
                }
            }
        }
        self.emit().await;
        Ok(())
    }

    async fn ensure_portable_root(&self) -> EmissaryResult<()> {
        mkdir_p(&self.user_data()).await?;
        write_file(&self.file("portable.txt"), PORTABLE_TEXT).await
    }

    async fn download(&self, release: &EmissaryAsset, signal: &AbortSignal, on_progress: &mut (dyn FnMut(u64, u64) -> Result<(), ()> + Send)) -> EmissaryResult<String> {
        use tokio::io::AsyncWriteExt;
        let file = join(&[&self.file("download"), &download_name(&release.asset_name)]);
        mkdir_p(&dirname(&file)).await?;
        let init = FetchInit { headers: vec![("User-Agent", USER_AGENT.into())], signal: Some(signal.clone()), ..FetchInit::default() };
        let mut res = match self.fetch_retrying(&release.url, init, true, &NO_ANSWER_RETRY_MS).await {
            Ok(res) => res,
            Err(err) => {
                if signal.aborted() {
                    return Err(EmissaryError::cancelled());
                }
                return Err(EmissaryError::emissary(format!("Could not download Emissary ({})", err.fetch_message())));
            }
        };
        if !res.ok() || res.body.is_none() {
            return Err(EmissaryError::emissary(format!("Could not download Emissary: HTTP {}", res.status)));
        }
        let mut hash = sha2::Sha256::new();
        let mut out = tokio::fs::File::create(&file).await.map_err(|e| EmissaryError::io(&e, "open", &file))?;
        let mut got: f64 = 0.0;
        let mut body = res.body.take().expect("a body");
        let streamed: EmissaryResult<()> = async {
            while let Some(value) = body.chunk().await? {
                got += value.len() as f64;
                if got > release.size {
                    return Err(EmissaryError::emissary("Emissary's download is larger than expected."));
                }
                hash.update(&value);
                out.write_all(&value).await.map_err(|e| EmissaryError::from(ppo_common::node_error::NodeError::from_io_call(&e, "write")))?;
                let _ = on_progress(got as u64, release.size as u64);
            }
            Ok(())
        }
        .await;
        if let Err(err) = streamed {
            drop(out);
            if signal.aborted() {
                return Err(EmissaryError::cancelled());
            }
            return Err(as_disk_space_error(err, self.root(), "Emissary", None).await);
        }
        out.flush().await.map_err(|e| EmissaryError::from(ppo_common::node_error::NodeError::from_io_call(&e, "write")))?;
        drop(out);
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != release.size || release.sha256.as_ref().is_some_and(|s| !s.is_empty() && *s != digest) {
            return Err(EmissaryError::emissary("Emissary's download is damaged (its size or sha256 does not match). Try again."));
        }
        Ok(file)
    }

    /// Extracts the Settings disc's game partition into game/DATA.
    async fn prepare_game_files(&self, signal: &AbortSignal) -> EmissaryResult<()> {
        let Some(iso) = (self.0.opts.iso_path)().filter(|i| !i.is_empty()) else {
            return Err(EmissaryError::emissary("Choose your Brawl disc image in Settings > Game first."));
        };
        let Ok(stat) = ppo_common::fs_stat::metadata_async(&iso).await else {
            return Err(EmissaryError::emissary(format!("The disc image {iso} was not found.")));
        };
        if self.use_image_for_game_inner(Some(signal)).await? {
            return Ok(());
        }
        self.set_job(Some(EmissaryJob { kind: JobKind::GameFiles, phase: JobPhase::GameFiles, current: 0.0, total: 100.0 }));
        let game_root = join(&[self.root(), "game"]);
        let partial = format!("{game_root}.partial");
        self.write_json("game.json", None).await?;
        remove_tree(&partial).await?;
        // The old files go first: a new disc's need the same room.
        remove_tree(&game_root).await?;
        ppo_dolphin_install::disk_space::ensure_free_space(self.root(), GAME_FILES_BYTES, "Brawl's game files", None).await?;
        let extracted: EmissaryResult<()> = async {
            let extract = self.0.opts.extract.clone().unwrap_or_else(default_extract);
            let this = self.clone();
            let on_percent: Arc<dyn Fn(f64) + Send + Sync> = Arc::new(move |percent| {
                let changed = {
                    let mut f = this.f();
                    match f.job.as_mut() {
                        Some(job) if job.current != percent => {
                            job.current = percent;
                            true
                        }
                        _ => false,
                    }
                };
                if changed {
                    this.emit_later();
                }
            });
            extract((self.0.opts.dolphin_tool)(), iso.clone(), partial.clone(), on_percent, signal.clone()).await?;
            if signal.aborted() {
                return Err(EmissaryError::cancelled());
            }
            if !fsx::exists(join(&[&partial, "DATA", "sys", "main.dol"])).await {
                return Err(EmissaryError::emissary("The disc image's game files could not be read (no sys/main.dol)."));
            }
            let log = |m: String| self.log(&format!("EmissaryRecomp: {m}"));
            move_tree(&partial, &game_root, MoveTreeOptions { log: Some(&log), ..MoveTreeOptions::default() })
                .await
                .map_err(|err| held_error(err.into(), "Brawl's game files"))
        }
        .await;
        if let Err(err) = extracted {
            let _ = remove_tree(&partial).await;
            return Err(as_disk_space_error(err, self.root(), "Brawl's game files", Some(GAME_FILES_BYTES)).await);
        }
        let mut files = Map::new();
        files.insert("v".into(), 1.into());
        files.insert("iso".into(), iso.clone().into());
        files.insert("size".into(), stat.len().into());
        files.insert("mtimeMs".into(), js_number::value(fsx::mtime_ms(&stat)));
        let bytes = folder_bytes(&game_root).await;
        files.insert("bytes".into(), js_number::value(bytes));
        files.insert("extractedAt".into(), iso_now().into());
        self.write_json("game.json", Some(&files)).await?;
        self.log(&format!("EmissaryRecomp: extracted {iso}'s game files ({} bytes) to {game_root}", js::number_to_string(bytes)));
        Ok(())
    }

    /// Deletes the program, the disc's files, its settings and saves.
    pub async fn remove(&self) -> EmissaryResult<()> {
        {
            let f = self.f();
            if f.running || f.playback_running > 0 || f.maker_running {
                return Err(EmissaryError::emissary("Close Emissary first."));
            }
            if f.job.is_some() {
                return Err(EmissaryError::emissary("Emissary is being downloaded. Cancel that first."));
            }
        }
        {
            let _guard = self.0.lock.lock().await;
            // Its Brawl save is a link to the netplay Dolphin's (launch.rs): the link goes, the save stays
            unlink_brawl_save(&join(&[&self.user_data(), "NAND"])).await?;
            for user_data in self.every_playback_user_data() {
                unlink_brawl_save(&join(&[&user_data, "NAND"])).await?;
                unlink_shared(&user_data).await?;
            }
            unlink_brawl_save(&join(&[&self.maker_user_data(), "NAND"])).await?;
            remove_tree(self.root()).await?;
        }
        self.f().last_error = None;
        self.log(&format!("EmissaryRecomp: removed {}", self.root()));
        self.emit().await;
        Ok(())
    }

    // ---- For the tests (they set these private members directly). ----

    #[doc(hidden)]
    pub fn test_set_release_at(&self, at: f64) {
        self.f().release_at = at;
    }

    #[doc(hidden)]
    pub fn test_set_running_flag(&self, running: bool) {
        self.f().running = running;
    }

    #[doc(hidden)]
    pub async fn test_apply_staged(&self) -> EmissaryResult<()> {
        self.apply_staged().await
    }

    #[doc(hidden)]
    pub fn test_set_probe(&self, probe: ProbeFn) {
        *self.0.probe.lock().unwrap() = Some(probe);
    }

    #[doc(hidden)]
    pub fn test_set_fetch(&self, fetch: Arc<dyn Fetch>) {
        *self.0.fetch.lock().unwrap() = fetch;
    }

    #[doc(hidden)]
    pub fn test_fetch(&self) -> Arc<dyn Fetch> {
        self.fetch_impl()
    }
}

/// `encodeURIComponent(text)`.
fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `dest` as `src`: its folders made, its files hard links of src's (one copy on disk, and no copy
/// of 500 MB at each start), symbolic links (a macOS bundle's) as they are. A file that can't be
/// linked (a file system without hard links) is copied.
pub fn link_tree<'a>(src: &'a str, dest: &'a str) -> BoxFuture<'a, EmissaryResult<()>> {
    Box::pin(async move {
        mkdir_p(dest).await?;
        for (name, is_dir, is_link) in read_dir_types(src).await? {
            let from = join(&[src, &name]);
            let to = join(&[dest, &name]);
            if is_dir {
                link_tree(&from, &to).await?;
            } else if is_link {
                let target = tokio::fs::read_link(&from).await.map_err(|e| EmissaryError::io(&e, "readlink", &from))?;
                fsx::symlink(&target, Path::new(&to)).await?;
            } else if tokio::fs::hard_link(&from, &to).await.is_err() {
                ppo_common::node_fs::copy_file(&from, &to, 0).await.map_err(EmissaryError::from)?;
            }
        }
        Ok(())
    })
}

/// The release's folder (the archive itself, or its one top folder, `EmissaryRecomp/`) and its
/// program in it: CI's `WiiCompiled[.exe]`, or v0.6.0's `engine/brawl-engine[.exe]`.
pub async fn find_program_root(dir: &str, platform: &str) -> EmissaryResult<Option<(String, String)>> {
    let mut tops = vec![dir.to_owned()];
    for (name, is_dir, _) in read_dir_types(dir).await? {
        if is_dir {
            tops.push(join(&[dir, &name]));
        }
    }
    for top in tops {
        for program in program_relative_paths(platform) {
            if fsx::exists(join(&[&top, &program])).await {
                return Ok(Some((top, program)));
            }
        }
    }
    Ok(None)
}

pub fn folder_bytes(dir: &str) -> BoxFuture<'_, f64> {
    Box::pin(async move {
        let mut total = 0.0;
        let mut entries = match tokio::fs::read_dir(dir).await {
            Ok(e) => e,
            Err(_) => return 0.0,
        };
        while let Ok(Some(e)) = entries.next_entry().await {
            let p = join(&[dir, &e.file_name().to_string_lossy()]);
            let Ok(t) = e.file_type().await else { continue };
            if t.is_dir() {
                total += folder_bytes(&p).await;
            } else if t.is_file() {
                total += ppo_common::fs_stat::metadata_async(&p).await.map_or(0.0, |m| m.len() as f64);
            }
        }
        total
    })
}

/// The system's tar. On Windows its own (bsdtar, in System32): a GNU tar earlier on the PATH, such
/// as Git for Windows', takes the `C:` of a path for a remote host.
pub fn system_tar() -> String {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        join(&[&root, "System32", "tar.exe"])
    } else {
        "tar".into()
    }
}

/// `spawn(program, args, { windowsHide: true, cwd, stdio })`, as Node starts it (node_spawn).
fn spawn_hidden(program: &str, args: &[&str], cwd: Option<String>, stdio: [NodeStdio; 3]) -> std::io::Result<NodeChild> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    node_spawn::spawn(program, &args, &NodeSpawnOptions { cwd, stdio, windows_hide: true, ..Default::default() })
}

/// A pipe read to its end and thrown away (`stream.resume()`).
async fn drain(pipe: Option<NodeChildOutput>) {
    use tokio::io::AsyncReadExt;
    if let Some(mut pipe) = pipe {
        let mut buffer = [0u8; 4096];
        while matches!(pipe.read(&mut buffer).await, Ok(n) if n > 0) {}
    }
}

/// Node's `spawn` error text: `spawn <file> <code>`.
fn spawn_error(program: &str, err: &std::io::Error) -> EmissaryError {
    let code = ppo_common::node_error::code_of(err);
    let mut out = EmissaryError::plain(format!("spawn {program} {code}"));
    out.js.code = Some(code.to_owned());
    out
}

/// A zip with node-stream-zip's checks (it refuses entries outside `dir`), a .tar.gz with the system's tar.
pub async fn unpack_archive(archive: String, dir: String, signal: AbortSignal) -> EmissaryResult<()> {
    static ZIP: OnceLock<Regex> = OnceLock::new();
    if re(&ZIP, r"(?i)\.zip$").is_match(&archive) {
        return tokio::task::spawn_blocking(move || extract_zip(&archive, &dir)).await.expect("the unpack's thread");
    }
    run_tar(&system_tar(), &archive, &dir, signal).await
}

/// `spawn(tar, ["-xzf", archive, "-C", dir], { windowsHide: true, signal })` and its answer.
pub async fn run_tar(tar: &str, archive: &str, dir: &str, signal: AbortSignal) -> EmissaryResult<()> {
    let mut child = spawn_hidden(tar, &["-xzf", archive, "-C", dir], None, [NodeStdio::Pipe; 3]).map_err(|e| spawn_error(tar, &e))?;
    let killer = child.killer();
    // (Its stdout is a pipe nobody reads, as Node's; Node drains it once the program has exited.)
    let _stdout = child.stdout.take();
    let mut stderr = child.stderr.take().expect("stderr");
    let read = async {
        use tokio::io::AsyncReadExt;
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text).await;
        String::from_utf8_lossy(&text).into_owned()
    };
    let waited = async { tokio::join!(child.wait(), read) };
    let (status, text) = tokio::select! {
        done = waited => done,
        _ = signal.wait() => {
            // spawn's signal: the program is ended, and the AbortError rejects.
            killer.kill();
            return Err(EmissaryError::plain("The operation was aborted"));
        }
    };
    match status.ok().and_then(|s| s.code()) {
        Some(0) => Ok(()),
        code => {
            let why = if js::trim(&text).is_empty() { code.map_or("null".into(), |c| c.to_string()) } else { js::trim(&text).to_owned() };
            Err(EmissaryError::emissary(format!("tar could not unpack Emissary: {why}")))
        }
    }
}

/// node-stream-zip's `extract(null, dir)`: its folders first, then each file, in the archive's order.
fn extract_zip(archive: &str, dir: &str) -> EmissaryResult<()> {
    use ppo_dolphin_install::stream_zip::StreamZip;
    use std::io::Write;
    let zip = StreamZip::open(archive)?;
    let entries = zip.entries().to_vec();
    let mut dirs: Vec<Vec<String>> = Vec::new();
    let mut seen = HashSet::new();
    for e in &entries {
        let rel = if e.is_directory { e.name.clone() } else { dirname(&e.name) };
        if rel.is_empty() || rel == "." || !seen.insert(rel.clone()) {
            continue;
        }
        let mut parts: Vec<String> = rel.split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect();
        if !parts.is_empty() {
            dirs.push(parts.clone());
        }
        while parts.len() > 1 {
            parts.pop();
            let joined = parts.join("/");
            if !seen.insert(joined) {
                break;
            }
            dirs.push(parts.clone());
        }
    }
    dirs.sort_by_key(|d| d.len());
    for d in dirs {
        let mut parts: Vec<&str> = vec![dir];
        parts.extend(d.iter().map(String::as_str));
        let at = join(&parts);
        ppo_common::fs_stat::create_dir_all(&at).map_err(|e| EmissaryError::io(&e, "mkdir", &at))?;
    }
    for e in entries.iter().filter(|e| !e.is_directory) {
        let target = join(&[dir, &e.name]);
        let mut stream = zip.stream(&e.name)?;
        let mut out = std::fs::File::create(&target).map_err(|err| EmissaryError::io(&err, "open", &target))?;
        while let Some(piece) = stream.next()? {
            out.write_all(&piece).map_err(|err| EmissaryError::from(ppo_common::node_error::NodeError::from_io_call(&err, "write")))?;
        }
    }
    Ok(())
}

fn default_unpack() -> UnpackFn {
    Arc::new(|archive, dir, signal| Box::pin(unpack_archive(archive, dir, signal)))
}

/// `WiiCompiled.exe --engine`: the engine file the loader starts on this computer
/// (`engine_usa.dll`, or `engine_usa_v2.dll` without AVX2), decided by the same check the engines
/// make of the processor themselves; None when it gives no answer. Only for loaders that answer it
/// (missing_engine): an older one would start the game.
pub async fn ask_engine(exe: String) -> Option<String> {
    use tokio::io::AsyncReadExt;
    // spawn(exe, [ENGINE_QUERY], { cwd, windowsHide, timeout, stdio: ["ignore", "pipe", "ignore"] })
    let mut child = spawn_hidden(&exe, &[ENGINE_QUERY], Some(dirname(&exe)), [NodeStdio::Ignore, NodeStdio::Pipe, NodeStdio::Ignore]).ok()?;
    let killer = child.killer();
    let mut stdout = child.stdout.take()?;
    let run = async {
        let mut out = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            match stdout.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    out.extend_from_slice(&buffer[..n]);
                    if String::from_utf8_lossy(&out).encode_utf16().count() > 256 {
                        killer.kill();
                    }
                }
            }
        }
        let exit = child.wait_exit().await.ok();
        (exit.and_then(|e| e.code), String::from_utf8_lossy(&out).into_owned())
    };
    let Ok((code, out)) = tokio::time::timeout(std::time::Duration::from_millis(ENGINE_QUERY_TIMEOUT_MS), run).await else {
        // spawn's timeout: the program is ended (and closes without a code).
        killer.kill();
        return None;
    };
    let name = js::trim(&out);
    static NAME: OnceLock<Regex> = OnceLock::new();
    (code == Some(0) && re(&NAME, r"(?i)^engine_[a-z]+(_v2)?\.dll$").is_match(name)).then(|| name.to_owned())
}

fn default_ask_engine() -> EngineQuery {
    Arc::new(|exe| Box::pin(ask_engine(exe)))
}

/// `WiiCompiled --probe-disc <image>`: whether the program reads the image in place (it writes nothing).
pub async fn run_probe(program: String, image: String, signal: Option<AbortSignal>) -> Probed {
    use tokio::io::AsyncReadExt;
    if signal.as_ref().is_some_and(AbortSignal::aborted) {
        return Probed { code: None, line: "The operation was aborted".into() };
    }
    // spawn(program, ["--probe-disc", image], { cwd, windowsHide, signal, timeout, stdio: ["ignore", "pipe", "ignore"] })
    let mut child = match spawn_hidden(&program, &["--probe-disc", &image], Some(dirname(&program)), [NodeStdio::Ignore, NodeStdio::Pipe, NodeStdio::Ignore]) {
        Ok(c) => c,
        Err(e) => return Probed { code: None, line: spawn_error(&program, &e).message().to_owned() },
    };
    let killer = child.killer();
    let mut stdout = child.stdout.take().expect("stdout");
    let run = async {
        let mut out = String::new();
        let mut buffer = [0u8; 4096];
        // Node's `timeout`: the child is killed and closes without an exit code.
        let deadline = tokio::time::sleep(std::time::Duration::from_millis(PROBE_TIMEOUT_MS));
        tokio::pin!(deadline);
        let mut killed = false;
        loop {
            tokio::select! {
                read = stdout.read(&mut buffer) => match read {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if out.encode_utf16().count() < 65536 {
                            out.push_str(&String::from_utf8_lossy(&buffer[..n]));
                        }
                    }
                },
                _ = &mut deadline, if !killed => {
                    killed = true;
                    killer.kill();
                }
            }
        }
        let code = child.wait_exit().await.ok().and_then(|e| e.code).map(|c| c as i32);
        (code, out)
    };
    let stopped = async {
        match &signal {
            Some(s) => s.wait().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        (code, out) = run => Probed {
            code,
            line: out.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).find(|l| l.starts_with("disc-probe:")).map(|l| js::trim(l).to_owned()).unwrap_or_default(),
        },
        _ = stopped => {
            // spawn's signal: the program is ended, and the AbortError's message is the line.
            killer.kill();
            Probed { code: None, line: "The operation was aborted".into() }
        }
    }
}

fn default_probe() -> ProbeFn {
    Arc::new(|program, image, signal| Box::pin(run_probe(program, image, signal)))
}

/// `DolphinTool extract -g`: only the game partition, as `<out>/DATA/{sys,files}`.
pub async fn run_extract(tool: String, iso: String, out: String, on_percent: Arc<dyn Fn(f64) + Send + Sync>, signal: AbortSignal) -> EmissaryResult<()> {
    use tokio::io::AsyncReadExt;
    if signal.aborted() {
        return Err(EmissaryError::cancelled());
    }
    // spawn(tool, [...], { windowsHide: true, signal }): every handle a pipe; stdout read and thrown away.
    let mut child = spawn_hidden(&tool, &["extract", "-i", &iso, "-o", &out, "-g"], None, [NodeStdio::Pipe; 3]).map_err(|e| spawn_error(&tool, &e))?;
    let killer = child.killer();
    let stdout = child.stdout.take();
    let mut stderr = child.stderr.take().expect("stderr");
    let run = async {
        let drained = tokio::spawn(drain(stdout));
        let mut pending = String::new();
        let mut last_error = String::new();
        let mut buffer = [0u8; 4096];
        loop {
            match stderr.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.push_str(&String::from_utf8_lossy(&buffer[..n]));
                    let mut lines: Vec<String> = pending.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect();
                    pending = lines.pop().unwrap_or_default();
                    for line in lines {
                        if let Some(percent) = parse_extract_progress(&line) {
                            on_percent(percent);
                        } else if !js::trim(&line).is_empty() {
                            last_error = js::trim(&line).to_owned();
                        }
                    }
                }
            }
        }
        let _ = drained.await;
        (child.wait_exit().await.ok().and_then(|e| e.code), last_error)
    };
    let (code, last_error) = tokio::select! {
        done = run => done,
        _ = signal.wait() => {
            // spawn's signal: the program is ended.
            killer.kill();
            return Err(EmissaryError::cancelled());
        }
    };
    if signal.aborted() {
        return Err(EmissaryError::cancelled());
    }
    if code == Some(0) {
        return Ok(());
    }
    let why = if last_error.is_empty() { format!("exit {}", code.map_or("null".into(), |c| c.to_string())) } else { last_error };
    Err(EmissaryError::emissary(format!("DolphinTool could not extract the disc: {why}")))
}

fn default_extract() -> ExtractFn {
    Arc::new(|tool, iso, out, on_percent, signal| Box::pin(run_extract(tool, iso, out, on_percent, signal)))
}
