//! Snapshots made ahead (docs/design/game-switch.md §4.4). A search of several games switches the running game to the
//! one its match is in from a snapshot of that game; the game itself keeps one of each game it ran, at its menus. The
//! launcher makes the others in the background so the first match in a game is a switch too: while no game runs, for
//! each installed engine (Dolphin always, EmissaryRecomp once it is installed) and each installed game that plays
//! online, a hidden engine of its own boots the game, signed out, keeps the snapshot at its menus and quits, and the
//! snapshot goes into the player's folder. One at a time, at low priority; any launch stops it at once.
//!
//! A snapshot is made again when what went into it changes: the engine, the game's card or boot file, the Brawl save
//! (rules, names: a snapshot holds the save of its boot) or the engine's settings. The engine checks its own
//! fingerprint before a switch (core GameSwitchKept); this record only says when the launcher should make one.

use crate::abort::{AbortController, AbortSignal};
use crate::error::{DolphinError, DolphinResult};
use crate::js::{cmp_utf16, date_now, js_trim, json_stringify_value_pretty, math_round, number_to_string};
use crate::node_path;
use crate::room_handoff::NowFn;
use futures::future::{BoxFuture, FutureExt, Shared};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

/// A maker that failed waits this long before the same snapshot is tried again.
const RETRY_AFTER_FAILURE_MS: i64 = 60 * 60 * 1000;

/// Makers start only once no game has run for this long: never one after the other as a game closes (bug report #538
/// and Discord, 2026-12-09: players saw Dolphin start and quit again and again once they left a game).
pub const SNAPSHOT_IDLE_MS: i64 = 2 * 60 * 1000;

/// A snapshot is made at most this often, whatever changed (a failed one too): whatever keeps changing what goes into
/// it, its maker does not run again and again.
pub const SNAPSHOT_REMAKE_MS: i64 = 10 * 60 * 1000;

/// A maker that has not kept its snapshot by then is ended.
pub const SNAPSHOT_MAKER_TIMEOUT_MS: u64 = 120_000;

/// With a fingerprint (`SnapshotMakersOptions::fingerprint`), a whole look (each game's card set up as Play would, what
/// went into each snapshot) runs at least this often even when the fingerprint stays the same: whatever it might miss
/// is looked at again by then (board card, 2026-12-15: the 30 s look was the idle launcher's largest cost).
pub const SNAPSHOT_FULL_CHECK_MS: i64 = 10 * 60 * 1000;

/// A snapshot's file name for build `key`, as core GameSwitchKept::Path makes it (letters, digits, + and - kept).
pub fn snapshot_key_file(key: &str) -> String {
    // key.replace(/[^A-Za-z0-9+-]/g, "_"): every UTF-16 unit that is not one of them.
    key.encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(b) if b.is_ascii_alphanumeric() || b == b'+' || b == b'-' => b as char,
            _ => '_',
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotEngine {
    Dolphin,
    Emissary,
}

impl SnapshotEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            SnapshotEngine::Dolphin => "dolphin",
            SnapshotEngine::Emissary => "emissary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotTarget {
    pub engine: SnapshotEngine,
    pub key: String,
    pub name: String,
    pub card: String,
    pub boot: String,
    /// A mod of Project+'s folder on its card (EmissaryRecomp installs that folder's codes); none: Project+'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

pub struct SnapshotMakersOptions {
    /// A game, a replay, a render or an install runs (or is about to): no maker then.
    pub busy: Box<dyn Fn() -> bool + Send + Sync>,
    /// What should have a snapshot now (prepares the games' cards as Play would).
    pub targets: Box<dyn Fn() -> BoxFuture<'static, DolphinResult<Vec<SnapshotTarget>>> + Send + Sync>,
    /// What went into a snapshot of `target`, beyond its card and boot (the engine, its settings, the save).
    pub inputs: Box<dyn Fn(SnapshotTarget) -> BoxFuture<'static, DolphinResult<Vec<String>>> + Send + Sync>,
    /// Where the player's engine keeps `target`'s snapshot (its .sav; the .json beside it).
    pub snapshot_path: Box<dyn Fn(&SnapshotTarget) -> String + Send + Sync>,
    /// Runs the hidden maker of `target`; resolves true once its snapshot is in the player's folder.
    pub make: Box<dyn Fn(SnapshotTarget, AbortSignal) -> BoxFuture<'static, DolphinResult<bool>> + Send + Sync>,
    /// The record of what each snapshot was made from.
    pub record_file: Box<dyn Fn() -> String + Send + Sync>,
    /// Where what each snapshot was made from is kept part by part (each hashed), so that the log says which part
    /// changed when a snapshot is made again (bug report #747: a player saw every snapshot made again now and then,
    /// and the log could not say why). None: not kept, and the log says nothing of it.
    pub parts_file: Option<Box<dyn Fn() -> String + Send + Sync>>,
    /// What `inputs`' parts are, in their order: the log's names for them.
    pub input_names: &'static [&'static str],
    pub log: Box<dyn Fn(&str) + Send + Sync>,
    /// How often to look (ms).
    pub interval_ms: Option<u64>,
    /// A cheap stamp (file sizes and times, settings) of everything `targets` and `inputs` are made from, or None
    /// when it can't be trusted now (the last setup of a game failed). Each look first takes it with what was seen of
    /// the last whole look's targets (their card, boot file and snapshot files) and the record: when all of it is as
    /// at the start of a whole look that found every snapshot up to date or waiting on a timer, nothing is set up
    /// again until one of them changes, a timer is due or SNAPSHOT_FULL_CHECK_MS has passed. None:
    /// every look is a whole one.
    pub fingerprint: Option<Box<dyn Fn() -> BoxFuture<'static, Option<String>> + Send + Sync>>,
    /// How long no game must have run before a maker starts (ms; SNAPSHOT_IDLE_MS).
    pub idle_ms: Option<i64>,
    /// The clock (tests).
    pub now: Option<NowFn>,
}

/// `stat`'s `mtimeMs`: milliseconds, with the fraction the file system keeps.
fn mtime_ms(meta: &std::fs::Metadata) -> f64 {
    let Ok(modified) = meta.modified() else {
        return 0.0;
    };
    // (Node: seconds * 1000 + nanoseconds / 1e6.)
    match modified.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as f64 * 1e3 + since.subsec_nanos() as f64 / 1e6,
        Err(before) => {
            let before = before.duration();
            -(before.as_secs() as f64 * 1e3 + before.subsec_nanos() as f64 / 1e6)
        }
    }
}

/// A file's size and time, or "none": a change of either makes a new snapshot.
pub async fn file_stamp(file: &str) -> String {
    match ppo_common::fs_stat::metadata_async(file).await {
        Ok(s) => format!("{}@{}", s.len(), number_to_string(math_round(mtime_ms(&s)))),
        Err(_) => "none".to_string(),
    }
}

/// `readdir(dir)`: the names in the folder.
async fn readdir(dir: &str) -> std::io::Result<Vec<String>> {
    let mut entries = tokio::fs::read_dir(dir).await?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    ppo_common::node_fs::sort_as_readdir(&mut names, |n| n);
    Ok(names)
}

/// The newest change in a folder (the Brawl save): a snapshot holds the save of its boot.
pub async fn folder_stamp(dir: &str) -> String {
    let mut newest: f64 = 0.0;
    let Ok(names) = readdir(dir).await else {
        return "none".to_string();
    };
    for name in names {
        if let Ok(s) = ppo_common::fs_stat::metadata_async(node_path::join(&[dir, &name])).await {
            newest = newest.max(mtime_ms(&s));
        }
    }
    number_to_string(math_round(newest))
}

/// What a settings file's section leaves out of a snapshot: all of it, or these keys.
enum Skipped {
    All,
    Keys(&'static [SkipKey]),
}

enum SkipKey {
    Name(&'static str),
    /// `/^<prefix>\d+$/` (`one`: exactly one digit, `/^<prefix>\d$/`).
    Numbered { prefix: &'static str, one: bool },
}

impl SkipKey {
    fn matches(&self, key: &str) -> bool {
        match self {
            SkipKey::Name(name) => *name == key,
            SkipKey::Numbered { prefix, one } => key.strip_prefix(prefix).is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && (!one || digits.len() == 1)
            }),
        }
    }
}

/// The settings files `snapshotSettings` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFile {
    DolphinIni,
    GfxIni,
}

impl SettingsFile {
    pub fn name(self) -> &'static str {
        match self {
            SettingsFile::DolphinIni => "Dolphin.ini",
            SettingsFile::GfxIni => "GFX.ini",
        }
    }
}

/// The settings of Dolphin.ini and GFX.ini no snapshot holds, by section (`All`: the whole section). A snapshot is the
/// emulated machine at the game's menus: the engine's own settings that shape it (MMU, CPU core, DSP HLE or LLE, EFB
/// and XFB copies to RAM) count, what only draws, sounds or is the launcher's own does not, nor what the maker sets
/// itself (Null video, no sound, no controllers, the card read-only, its own NAND). Until bug report #629 (2026-12-12,
/// launcher 0.2.45) both files counted whole: the chat window's place, the input delay after an online game on
/// Automatic, a graphics setting, any setting in [Online] made every snapshot again, up to ten hidden engines in a row.
/// [Online] Music counts: with music off the game's music share is set to 0 in its memory (GameBridge ApplyMusicOff,
/// the "[P+] Music Off" patch), so a snapshot made then would switch to a game with no music once it is on again.
fn settings_no_snapshot_holds(name: SettingsFile, section: &str) -> Option<Skipped> {
    Some(match name {
        SettingsFile::DolphinIni => match section {
            "General" => Skipped::Keys(&[
                SkipKey::Name("ISOPaths"),
                SkipKey::Name("RecursiveISOPaths"),
                SkipKey::Name("UseDiscordPresence"),
                SkipKey::Name("NANDRootPath"),
                SkipKey::Numbered { prefix: "ISOPath", one: false },
            ]),
            "Core" => Skipped::Keys(&[
                SkipKey::Name("GFXBackend"),
                SkipKey::Name("EmulationSpeed"),
                SkipKey::Name("WiiSDCardAllowWrites"),
                SkipKey::Numbered { prefix: "SIDevice", one: true },
            ]),
            "DSP" => Skipped::Keys(&[SkipKey::Name("Backend"), SkipKey::Name("Volume")]),
            "Online" | "Analytics" | "Interface" | "Display" | "NetPlay" | "SDL_Hints" | "BluetoothPassthrough"
            | "USBPassthrough" | "AutoUpdate" | "GameList" => Skipped::All,
            _ => return None,
        },
        SettingsFile::GfxIni => match section {
            "Settings" | "Enhancements" | "Hardware" | "Stereoscopy" => Skipped::All,
            _ => return None,
        },
    })
}

/// The [Online] settings a snapshot holds (`settings_no_snapshot_holds`).
const ONLINE_SETTINGS_A_SNAPSHOT_HOLDS: [&str; 1] = ["Music"];

/// What every JavaScript object has besides its own keys: a section's name is looked up as in a
/// plain object, so a section with one of these names is not "a section with nothing left out"
/// but a value that is no list, and its first setting fails (kept: the settings stamp is "none"
/// for such a file).
const OBJECT_PROTOTYPE_NAMES: [&str; 12] = [
    "constructor",
    "__defineGetter__",
    "__defineSetter__",
    "hasOwnProperty",
    "__lookupGetter__",
    "__lookupSetter__",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toString",
    "valueOf",
    "__proto__",
    "toLocaleString",
];

/// `/^\[(.*)\]$/`: the name in a header line (`.` is any character but a line's end).
fn header_of(line: &str) -> Option<&str> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    (!inner.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(inner)
}

/// The settings of an engine's Dolphin.ini or GFX.ini (`name`, `text`) that go into a snapshot, one `[Section] key =
/// value` line each, sorted: the same settings in another order, or a comment, make no new snapshot.
///
/// (An error for a setting in a section named as one of JavaScript's object members: a
/// TypeError.)
pub fn snapshot_settings(name: SettingsFile, text: &str) -> DolphinResult<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut section = "";
    for raw in text.split('\n') {
        // (`split(/\r?\n/)` and `trim()`: the "\r" before a line's end goes either way.)
        let line = js_trim(raw);
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(header) = header_of(line) {
            section = header;
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some((key, value)) => (js_trim(key), js_trim(value)),
            None => (line, ""),
        };
        let held = if name == SettingsFile::DolphinIni && section == "Online" {
            ONLINE_SETTINGS_A_SNAPSHOT_HOLDS.contains(&key)
        } else {
            match settings_no_snapshot_holds(name, section) {
                Some(Skipped::All) => false,
                Some(Skipped::Keys(keys)) => !keys.iter().any(|k| k.matches(key)),
                None => {
                    if OBJECT_PROTOTYPE_NAMES.contains(&section) {
                        return Err(DolphinError::new("(skipped ?? []).some is not a function"));
                    }
                    true
                }
            }
        };
        if held {
            lines.push(format!("[{section}] {key} = {value}"));
        }
    }
    lines.sort_by(|a, b| cmp_utf16(a, b));
    Ok(lines.join("\n"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `snapshotSettings` of the file `file`, hashed ("none" without it).
pub async fn settings_stamp(name: SettingsFile, file: &str) -> String {
    let Ok(bytes) = tokio::fs::read(file).await else {
        return "none".to_string();
    };
    match snapshot_settings(name, &String::from_utf8_lossy(&bytes)) {
        Ok(settings) => hex(&Sha256::digest(settings.as_bytes()))[..16].to_string(),
        Err(_) => "none".to_string(),
    }
}

/// What of the Brawl save in `dir` a snapshot holds, as the core reckons it (GameSwitchKept SaveStamp, which the
/// engine checks before a switch): autosv0/1.bin by their bytes without those every session changes (the record's
/// counters, the play time, the online games' rules, the padding before the checksum (zeros from Dolphin, 0xCC from
/// EmissaryRecomp) and the checksum), the other files by size and time. A session's
/// save makes no snapshot stale; a new name tag, a control or an option does. Until 2026-12-09 the save's newest time
/// counted, and nearly every game made every snapshot again once it closed.
///
/// (`usize::MAX`: to the file's end.)
pub const SAVE_SESSION_BYTES: [(usize, usize); 4] = [(0x2a0, 0x320), (0x7f0, 0x810), (0x81c, 0x82c), (0xc660, usize::MAX)];

pub async fn save_stamp(dir: &str) -> String {
    let Ok(mut names) = readdir(dir).await else {
        return "none".to_string();
    };
    names.sort_by(|a, b| cmp_utf16(a, b));
    let mut hash = Sha256::new();
    for name in names {
        hash.update(format!("{name}/").as_bytes());
        let file = node_path::join(&[dir, &name]);
        if name == "autosv0.bin" || name == "autosv1.bin" {
            let mut bytes = tokio::fs::read(&file).await.unwrap_or_else(|_| b"unread".to_vec());
            for (from, to) in SAVE_SESSION_BYTES {
                let (from, to) = (from.min(bytes.len()), to.min(bytes.len()));
                bytes[from..to].fill(0);
            }
            hash.update(&bytes);
        } else {
            hash.update(file_stamp(&file).await.as_bytes());
        }
    }
    hex(&hash.finalize())[..16].to_string()
}

/// A folder's files by name, size and time ("none" without it): any file added, removed or written changes it.
pub async fn listing_stamp(dir: &str) -> String {
    let Ok(mut names) = readdir(dir).await else {
        return "none".to_string();
    };
    names.sort_by(|a, b| cmp_utf16(a, b));
    let mut parts = Vec::with_capacity(names.len());
    for name in names {
        parts.push(format!("{name}={}", file_stamp(&node_path::join(&[dir, &name])).await));
    }
    hex(&Sha256::digest(parts.join("/").as_bytes()))
}

/// The order the makers go in: the games of the last search of several games first (a match there switches to one of
/// them), and among those as among the rest the engine Play plays with first; otherwise as given. A new engine release
/// makes every snapshot of it again, and a search started meanwhile stops the makers: the snapshot a switch needs should
/// not wait behind one of a game the player doesn't search (board card, 2026-12-09: Cobalt's was made by the switch
/// itself, behind REX Raturdays' makers that ran to their timeout).
pub fn order_snapshot_targets(targets: Vec<SnapshotTarget>, searched: &[String], plays_with: SnapshotEngine) -> Vec<SnapshotTarget> {
    let rank = |t: &SnapshotTarget| (if searched.contains(&t.key) { 0 } else { 2 }) + (if t.engine == plays_with { 0 } else { 1 });
    let mut ordered = targets;
    // (A stable sort: equal ranks stay as given.)
    ordered.sort_by_key(rank);
    ordered
}

/// Everything that went into a target's snapshot, part by part: what `TARGET_PART_NAMES` names, then `extra`.
async fn target_parts(target: &SnapshotTarget, extra: &[String]) -> Vec<String> {
    let mut parts = vec![
        target.engine.as_str().to_string(),
        target.key.clone(),
        file_stamp(&target.card).await,
        file_stamp(&target.boot).await,
    ];
    parts.extend(extra.iter().cloned());
    parts
}

/// The names of `target_parts`' own parts (the inputs' follow: SnapshotMakersOptions::input_names).
const TARGET_PART_NAMES: [&str; 4] = ["engine", "game", "card", "boot file"];

fn stamp_of(parts: &[String]) -> String {
    hex(&Sha256::digest(parts.join("|").as_bytes()))
}

/// The record's entry for a target: everything that went into its snapshot.
pub async fn target_stamp(target: &SnapshotTarget, extra: &[String]) -> String {
    stamp_of(&target_parts(target, extra).await)
}

/// Why a snapshot is made (again), for the log: the parts that changed since the last one was made (`kept`: their
/// hashes as the parts file has them), or what else it was.
pub fn why_made(kept: Option<&Value>, parts: &[String], input_names: &[&str], recorded: bool) -> String {
    let hashed: Vec<String> = parts.iter().map(|p| hex(&Sha256::digest(p.as_bytes()))[..16].to_string()).collect();
    let Some(Value::Array(kept)) = kept else {
        return if recorded { "made again: what changed was not kept".into() } else { "the first one".into() };
    };
    let changed: Vec<String> = hashed
        .iter()
        .enumerate()
        .filter(|(i, h)| kept.get(*i).and_then(Value::as_str) != Some(h.as_str()))
        .map(|(i, _)| match TARGET_PART_NAMES.get(i) {
            Some(name) => (*name).to_string(),
            None => input_names.get(i - TARGET_PART_NAMES.len()).map_or_else(|| format!("part {}", i + 1), |n| (*n).to_string()),
        })
        .collect();
    if changed.is_empty() {
        "made again: its files were gone".into()
    } else {
        format!("made again: {} changed", changed.join(", "))
    }
}

/// Each part of `parts` hashed, as the parts file keeps them.
fn hashed_parts(parts: &[String]) -> Value {
    Value::Array(parts.iter().map(|p| Value::String(hex(&Sha256::digest(p.as_bytes()))[..16].to_string())).collect())
}

/// The record file as `JSON.parse` gave it: an object, or (kept as it is) an array,
/// whose entries set in a pass are not written.
enum Record {
    Object(Map<String, Value>),
    Array { items: Vec<Value>, set: HashMap<String, String> },
}

impl Record {
    fn get(&self, id: &str) -> Option<&str> {
        match self {
            Record::Object(map) => map.get(id).and_then(Value::as_str),
            Record::Array { set, .. } => set.get(id).map(String::as_str),
        }
    }

    fn set(&mut self, id: &str, stamp: &str) {
        match self {
            Record::Object(map) => {
                map.insert(id.to_string(), Value::String(stamp.to_string()));
            }
            Record::Array { set, .. } => {
                set.insert(id.to_string(), stamp.to_string());
            }
        }
    }

    fn text(&self) -> String {
        match self {
            Record::Object(map) => json_stringify_value_pretty(&Value::Object(map.clone()), 1),
            Record::Array { items, .. } => json_stringify_value_pretty(&Value::Array(items.clone()), 1),
        }
    }
}

struct Failure {
    stamp: String,
    at: i64,
}

/// What a whole look that left nothing to do saw (SnapshotMakersOptions::fingerprint).
struct Settled {
    /// The options' fingerprint at its start.
    fingerprint: String,
    /// Its targets, and what was seen of their files and the record before each was looked at.
    targets: Vec<SnapshotTarget>,
    seen: String,
    /// When a whole look is due anyway (a failed or recent maker's wait ends, SNAPSHOT_FULL_CHECK_MS).
    until: i64,
}

/// What a look sees of a target's files besides its inputs: its card and boot file, and whether its snapshot is there.
async fn target_files_seen(target: &SnapshotTarget, sav: &str) -> String {
    let json = match sav.strip_suffix(".sav") {
        Some(stem) => format!("{stem}.json"),
        None => sav.to_string(),
    };
    let have = file_stamp(sav).await != "none" && file_stamp(&json).await != "none";
    format!("{}|{}|{}|{}|{have}", target.engine.as_str(), target.key, file_stamp(&target.card).await, file_stamp(&target.boot).await)
}

#[derive(Default)]
struct State {
    timer: Option<tokio::task::JoinHandle<()>>,
    running: Option<AbortController>,
    pass: Option<Shared<BoxFuture<'static, ()>>>,
    /// A maker that failed is not tried again for the same inputs for a while.
    failed: HashMap<String, Failure>,
    /// When each snapshot's maker last ran (SNAPSHOT_REMAKE_MS).
    last_run: HashMap<String, i64>,
    /// When a game was last seen running (or about to): makers wait SNAPSHOT_IDLE_MS after it.
    last_busy: i64,
    /// The last whole look, when it left nothing to do (SnapshotMakersOptions::fingerprint).
    settled: Option<Settled>,
    /// How many times the makers were told to stop, and that count as the look running now began: a look told to stop
    /// starts no maker, whatever it was at (setting the games up, reading what goes into a snapshot).
    stops: u64,
    look_began: u64,
}

impl State {
    /// The look running now was told to stop.
    fn look_stopped(&self) -> bool {
        self.stops != self.look_began
    }
}

struct Inner {
    opts: SnapshotMakersOptions,
    state: Mutex<State>,
}

pub struct SnapshotMakers {
    inner: Arc<Inner>,
}

impl Inner {
    fn now(&self) -> i64 {
        match &self.opts.now {
            Some(now) => now(),
            None => date_now(),
        }
    }

    fn idle(&self) -> bool {
        if (self.opts.busy)() {
            self.state.lock().unwrap().last_busy = self.now();
            return false;
        }
        self.now() - self.state.lock().unwrap().last_busy >= self.opts.idle_ms.unwrap_or(SNAPSHOT_IDLE_MS)
    }

    /// Looks for snapshots to make now (nothing when busy or already looking).
    fn kick(self: &Arc<Self>) {
        if self.state.lock().unwrap().pass.is_some() || !self.idle() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.pass.is_some() {
            return;
        }
        state.look_began = state.stops;
        let me = self.clone();
        // (The pass is cleared under the lock held here: never before it is set below.)
        let task = tokio::spawn(async move {
            if let Err(err) = me.run().await {
                (me.opts.log)(&format!("Game switch snapshots: {}", err.message));
            }
            me.state.lock().unwrap().pass = None;
        });
        state.pass = Some(
            async move {
                let _ = task.await;
            }
            .boxed()
            .shared(),
        );
    }

    fn stop_now(&self) -> Option<Shared<BoxFuture<'static, ()>>> {
        let now = self.now();
        let mut state = self.state.lock().unwrap();
        state.last_busy = now;
        state.stops += 1;
        if let Some(running) = &state.running {
            running.abort();
        }
        state.pass.clone()
    }

    async fn read_record(&self) -> Record {
        let empty = || Record::Object(Map::new());
        let Ok(bytes) = tokio::fs::read((self.opts.record_file)()).await else {
            return empty();
        };
        match serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) {
            Ok(Value::Object(map)) => Record::Object(map),
            Ok(Value::Array(items)) => Record::Array { items, set: HashMap::new() },
            _ => empty(),
        }
    }

    async fn write_record(&self, record: &Record) -> DolphinResult<()> {
        let file = (self.opts.record_file)();
        let dir = node_path::dirname(&file);
        crate::node_fs::mkdir_recursive(&dir).await?;
        let tmp = format!("{file}.tmp");
        tokio::fs::write(&tmp, record.text()).await.map_err(|e| DolphinError::fs(&e, "open", &tmp))?;
        ppo_common::node_fs::rename(&tmp, &file).await.map_err(DolphinError::from)?;
        Ok(())
    }

    /// The parts file (SnapshotMakersOptions::parts_file): each snapshot's parts, hashed. Empty without one.
    async fn read_parts(&self) -> Map<String, Value> {
        let Some(file) = &self.opts.parts_file else { return Map::new() };
        match tokio::fs::read(file()).await.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    /// Keeps the parts of the snapshot `id` just made (a failed write only leaves the log less to say).
    async fn keep_parts(&self, id: &str, parts: &[String]) {
        let Some(file) = &self.opts.parts_file else { return };
        let mut kept = self.read_parts().await;
        kept.insert(id.to_string(), hashed_parts(parts));
        let file = file();
        let tmp = format!("{file}.tmp");
        if tokio::fs::write(&tmp, json_stringify_value_pretty(&Value::Object(kept), 1)).await.is_ok() {
            let _ = ppo_common::node_fs::rename(&tmp, &file).await;
        }
    }

    /// What is seen now of `targets`' files and the record (Settled::seen).
    async fn files_seen(&self, targets: &[SnapshotTarget]) -> String {
        let mut parts = vec![file_stamp(&(self.opts.record_file)()).await];
        for target in targets {
            parts.push(target_files_seen(target, &(self.opts.snapshot_path)(target)).await);
        }
        parts.join("\n")
    }

    /// The fingerprint of this look, and whether the last whole look still holds (nothing to set up or make).
    async fn look(&self) -> (Option<String>, bool) {
        let Some(fingerprint) = &self.opts.fingerprint else {
            return (None, false);
        };
        let Some(fingerprint) = fingerprint().await else {
            return (None, false);
        };
        let settled = {
            let state = self.state.lock().unwrap();
            state.settled.as_ref().map(|s| (s.fingerprint.clone(), s.targets.clone(), s.seen.clone(), s.until))
        };
        let Some((was, targets, seen, until)) = settled else {
            return (Some(fingerprint), false);
        };
        let holds = was == fingerprint && self.now() < until && self.files_seen(&targets).await == seen;
        (Some(fingerprint), holds)
    }

    async fn run(&self) -> DolphinResult<()> {
        let (fingerprint, holds) = self.look().await;
        if holds {
            return Ok(());
        }
        self.state.lock().unwrap().settled = None;
        let start = self.now();
        let mut until = start + SNAPSHOT_FULL_CHECK_MS;
        // (The record as it was before this look wrote it: its own write makes one more whole look, never one less.)
        let record_seen = file_stamp(&(self.opts.record_file)()).await;
        let mut seen = vec![record_seen];
        let targets = (self.opts.targets)().await?;
        let mut record = self.read_record().await;
        for target in targets.iter().cloned() {
            if !self.idle() || self.state.lock().unwrap().look_stopped() {
                return Ok(());
            }
            // Seen before its stamp is taken: a change from here on is a change to the next look.
            if fingerprint.is_some() {
                seen.push(target_files_seen(&target, &(self.opts.snapshot_path)(&target)).await);
            }
            let id = format!("{}/{}", target.engine.as_str(), target.key);
            let parts = target_parts(&target, &(self.opts.inputs)(target.clone()).await?).await;
            let stamp = stamp_of(&parts);
            let sav = (self.opts.snapshot_path)(&target);
            // sav.replace(/\.sav$/, ".json")
            let json = match sav.strip_suffix(".sav") {
                Some(stem) => format!("{stem}.json"),
                None => sav.clone(),
            };
            let have = file_stamp(&sav).await != "none" && file_stamp(&json).await != "none";
            if record.get(&id) == Some(stamp.as_str()) && have {
                continue;
            }
            {
                let state = self.state.lock().unwrap();
                if let Some(failure) = state.failed.get(&id) {
                    if failure.stamp == stamp && self.now() - failure.at < RETRY_AFTER_FAILURE_MS {
                        until = until.min(failure.at + RETRY_AFTER_FAILURE_MS);
                        continue;
                    }
                }
                if let Some(ran) = state.last_run.get(&id) {
                    if self.now() - ran < SNAPSHOT_REMAKE_MS {
                        until = until.min(ran + SNAPSHOT_REMAKE_MS);
                        continue;
                    }
                }
            }
            let controller = AbortController::new();
            {
                let now = self.now();
                let mut state = self.state.lock().unwrap();
                // A launch came while the inputs were read: under the lock that `stop_now` aborts `running` under, so
                // it either stops the look here or finds the maker to end.
                if state.look_stopped() {
                    return Ok(());
                }
                state.last_run.insert(id.clone(), now);
                state.running = Some(controller.clone());
            }
            let t0 = date_now();
            let made = (self.opts.make)(target.clone(), controller.signal()).await;
            self.state.lock().unwrap().running = None;
            let made = made?;
            if controller.signal().aborted() {
                (self.opts.log)(&format!(
                    "Game switch snapshot of {} ({}) stopped: a game starts",
                    target.name,
                    target.engine.as_str()
                ));
                return Ok(());
            }
            if !made {
                (self.opts.log)(&format!("Game switch snapshot of {} ({}) was not made", target.name, target.engine.as_str()));
                let at = self.now();
                until = until.min(at + RETRY_AFTER_FAILURE_MS);
                self.state.lock().unwrap().failed.insert(id, Failure { stamp, at });
                continue;
            }
            self.state.lock().unwrap().failed.remove(&id);
            let elapsed = date_now() - t0;
            let why = match &self.opts.parts_file {
                Some(_) => {
                    let kept = self.read_parts().await;
                    format!(" ({})", why_made(kept.get(&id), &parts, self.opts.input_names, record.get(&id).is_some()))
                }
                None => String::new(),
            };
            (self.opts.log)(&format!("Game switch snapshot of {} ({}) made in {elapsed} ms{why}", target.name, target.engine.as_str()));
            record.set(&id, &stamp);
            self.write_record(&record).await?;
            self.keep_parts(&id, &parts).await;
        }
        // Every target up to date or waiting on a timer: the next looks only check the fingerprint until it changes.
        if let Some(fingerprint) = fingerprint {
            self.state.lock().unwrap().settled = Some(Settled { fingerprint, targets, seen: seen.join("\n"), until });
        }
        Ok(())
    }
}

impl SnapshotMakers {
    /// (In the launcher's tokio runtime: the passes and the timer are tasks of it.)
    pub fn new(opts: SnapshotMakersOptions) -> Self {
        let inner = Arc::new(Inner { opts, state: Mutex::new(State::default()) });
        // The launcher just opened: the player may be about to play.
        let now = inner.now();
        inner.state.lock().unwrap().last_busy = now;
        Self { inner }
    }

    pub fn start(&self) {
        {
            let mut state = self.inner.state.lock().unwrap();
            if state.timer.is_some() {
                return;
            }
            let inner = self.inner.clone();
            let period = Duration::from_millis(self.inner.opts.interval_ms.unwrap_or(30_000));
            state.timer = Some(tokio::spawn(async move {
                let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                loop {
                    timer.tick().await;
                    inner.kick();
                }
            }));
        }
        self.inner.kick();
    }

    pub fn dispose(&self) {
        if let Some(timer) = self.inner.state.lock().unwrap().timer.take() {
            timer.abort();
        }
        // `void this.stop()`
        let _ = self.inner.stop_now();
    }

    /// Looks for snapshots to make now (nothing when busy or already looking).
    pub fn kick(&self) {
        self.inner.kick();
    }

    /// A Play press, before its launch: the maker running stops at once and none starts for `idle_ms`. Not waited for
    /// (`stop` does, at the launch itself).
    pub fn hold(&self) {
        let _ = self.inner.stop_now();
    }

    /// The look running now was told to stop: setting up more games for it is work for nothing, and the launch waits.
    pub fn look_stopped(&self) -> bool {
        self.inner.state.lock().unwrap().look_stopped()
    }

    /// Resolves once the look running now has ended by itself, its makers with it (tests).
    pub async fn look_ended(&self) {
        let pass = self.inner.state.lock().unwrap().pass.clone();
        if let Some(pass) = pass {
            pass.await;
        }
    }

    /// A launch: the maker running stops at once (its snapshot is not kept); resolves once it has.
    pub async fn stop(&self) {
        if let Some(pass) = self.inner.stop_now() {
            pass.await;
        }
    }
}

impl Drop for SnapshotMakers {
    fn drop(&mut self) {
        // (Nothing holds the JavaScript object's timer either once it is disposed of; here the
        // timer must not outlive the makers.)
        if let Some(timer) = self.inner.state.lock().unwrap().timer.take() {
            timer.abort();
        }
    }
}
