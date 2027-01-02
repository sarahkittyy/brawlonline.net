//! Manual clips (docs/design/highlights.md §9): the playback Dolphin's Clip on the seek bar, then
//! "Save as highlight", lists the clip in its status (`savedClips`, Core/Rollback/ReplayPlayback.h).
//! Each is kept once in the settings (`manualClips`) with what the Highlights tab shows of its game
//! (players, date), and listed in Replays > Highlights > Manual Clips.
//!
//! A spectated game's file is a cache cleared at every start (docs/design/spectating.md §6.1): a
//! clip of one keeps a copy of the game in <Root Replay Folder>/Spectated, the clip pointing at the
//! copy. The game may still be going: the copy is cut after its last whole chunk (it plays as a
//! replay that ended there) and copied again as the game goes on, until its trailer is there.
//!
//! A room's game watched while sitting out (the netplay game's room watch,
//! ppo-dolphin-base's room_watch_files.rs) is kept the same way: the game writes a clipped game to
//! `<Online>/RoomWatch/` (cleared at its next start), and its clips come as a status too.
//!
//! With "Save Spectated Games" on, a spectated game (Multiview's too) watched to its end is kept the same way
//! without a clip ([`ManualClips::on_watching`]): the same copy as its clips'.
//!
//! The copy of a game watched to its end gets the fighter memory the playback game read while it was watched
//! (fighter_memory.rs), so it has stats and highlights as the player's own replays do.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono_tz::Tz;
use ppo_core::log::Scope;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::all_highlights::replay_date;
use super::fighter_memory::{fighters_path, has_fighters, unfinished_path, with_fighters};
use super::types::{HighlightPlayer, ManualClip};
use ppo_common::node_error::NodeError;
use crate::replay_format::{crc32, read_replay_header, ReplayHeaderInfo, ReplayMeta};
use crate::js;
use ppo_common::{js_date, node_path};

const LOG: Scope = Scope::new("highlights");

/// A kept spectated game is copied again this often while the game goes on.
const FOLLOW_MS: u64 = 5000;
/// ... and given up on once its file hasn't changed for this long (the stream stopped).
const FOLLOW_IDLE_MS: u64 = 15 * 60_000;
/// How long the playback game may still be writing the last of a game's fighter memory once the game was watched to its
/// end, and how often it is looked for.
const FIGHTERS_WAIT: Duration = Duration::from_secs(3);
const FIGHTERS_LOOK: Duration = Duration::from_millis(100);
/// The kept games' folder, under the root replay folder.
pub const SPECTATED_FOLDER: &str = "Spectated";

type Saving = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

pub struct ManualClipsDeps {
    pub clips: Box<dyn Fn() -> Vec<ManualClip> + Send + Sync>,
    /// (What it fails with is the text of the log line: `String(err)`.)
    pub save: Box<dyn Fn(Vec<ManualClip>) -> Saving + Send + Sync>,
    /// `<playback User folder>/Spectate`.
    pub spectate_dir: Box<dyn Fn() -> String + Send + Sync>,
    /// `<netplay User folder>/Online/RoomWatch` (room watch's clipped games).
    pub room_watch_dir: Option<Box<dyn Fn() -> String + Send + Sync>>,
    /// The root replay folder.
    pub replay_dir: Box<dyn Fn() -> String + Send + Sync>,
    /// "Save Spectated Games".
    pub save_spectated: Box<dyn Fn() -> bool + Send + Sync>,
}

/// What a playback instance's status says of the spectated game it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Watching {
    /// The playback instance (the Replay Dolphin's, or a Multiview cell's).
    pub instance: String,
    pub command_id: String,
    /// Which of the request's games plays: a set's next game counts up.
    pub index: f64,
    pub path: String,
    /// Held at the game's end.
    pub at_end: bool,
}

/// A clip of a playback Dolphin's status (`ReplayPlaybackStatus["savedClips"][number]`).
// ppo_dolphin_base::types::SavedClip is the same type; that crate has copies of this crate's types,
// so it is the one that would depend on this one.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedClip {
    pub path: String,
    pub start_frame: f64,
    pub end_frame: f64,
}

enum Message {
    Clip(SavedClip),
    /// A spectated game watched to its end.
    Watched(String),
    Idle(oneshot::Sender<()>),
}

struct Inner {
    deps: ManualClipsDeps,
    /// Spectated games kept: the spectated file, its copy.
    kept: Mutex<HashMap<String, Arc<KeptGame>>>,
}

pub struct ManualClips {
    /// The status' clips already handled in this launcher run.
    seen: Mutex<HashSet<String>>,
    /// Each playback instance's spectated game, as its last status had it.
    watching: Mutex<HashMap<String, Watching>>,
    queue: mpsc::UnboundedSender<Message>,
}

impl ManualClips {
    /// (On the async runtime: the clips handed over are kept by a task of their own.)
    pub fn new(deps: ManualClipsDeps) -> Self {
        let (queue, mut handed) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner { deps, kept: Mutex::new(HashMap::new()) });
        tokio::spawn(async move {
            while let Some(message) = handed.recv().await {
                match message {
                    Message::Clip(clip) => inner.add_logged(clip).await,
                    Message::Watched(path) => inner.keep_watched(&path).await,
                    Message::Idle(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        ManualClips { seen: Mutex::default(), watching: Mutex::default(), queue }
    }

    /// A playback Dolphin's status: its clips not yet kept, one at a time.
    pub fn on_status(&self, saved_clips: &[SavedClip]) {
        for clip in saved_clips {
            if !clip.start_frame.is_finite() || !clip.end_frame.is_finite() || clip.end_frame <= clip.start_frame {
                continue;
            }
            let key = format!("{}|{}|{}", clip.path, js::number_to_string(clip.start_frame), js::number_to_string(clip.end_frame));
            if !self.seen.lock().unwrap().insert(key) {
                continue;
            }
            let _ = self.queue.send(Message::Clip(clip.clone()));
        }
    }

    /// A status of a spectated game: the game is kept once it was watched to its end, which is when playback holds
    /// there, or went on to the set's next game. One left before its end is not (a look at many games would fill the
    /// folder).
    pub fn on_watching(&self, now: Watching) {
        let before = self.watching.lock().unwrap().insert(now.instance.clone(), now.clone());
        if let Some(before) = before {
            if before.command_id == now.command_id && before.index < now.index {
                let _ = self.queue.send(Message::Watched(before.path));
            }
        }
        if now.at_end {
            let _ = self.queue.send(Message::Watched(now.path));
        }
    }

    /// Waits for the clips and games handed over so far (tests).
    pub async fn idle(&self) {
        let (done, waited) = oneshot::channel();
        if self.queue.send(Message::Idle(done)).is_ok() {
            let _ = waited.await;
        }
    }
}

async fn off_thread<T: Send + 'static>(job: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(job).await.unwrap_or_else(|err| Err(format!("Error: {err}")))
}

/// `readReplayHeader(file)`; what it fails with as `String(err)`.
async fn header_of(file: &str) -> Result<ReplayHeaderInfo, String> {
    let path = file.to_string();
    off_thread(move || read_replay_header(&path).map_err(|err| err.to_string())).await
}

impl Inner {
    async fn add_logged(&self, clip: SavedClip) {
        if let Err(err) = self.add(&clip).await {
            LOG.error(format!("manual clip of {}: {err}", clip.path));
        }
    }

    /// A spectated game watched to its end, with "Save Spectated Games" on. One that was cut (its uploader left) has
    /// no trailer and is not kept. One kept for its clip, whatever the setting, gets its fighter memory here.
    async fn keep_watched(&self, path: &str) {
        if !is_inside(path, &(self.deps.spectate_dir)()) {
            return;
        }
        // (Every status at the end comes here: a game kept whole is looked at no more.)
        let known = self.kept.lock().unwrap().get(path).cloned();
        if known.is_none() && !(self.deps.save_spectated)() {
            return;
        }
        if let Some(game) = known {
            if game.state.lock().await.complete {
                game.add_fighters().await;
                return;
            }
        }
        let file = path.to_owned();
        if !off_thread(move || Ok(has_trailer(&file))).await.unwrap_or(false) {
            return;
        }
        match self.keep(path, false).await {
            Ok(dest) => LOG.info(format!("spectated game saved: {dest}")),
            Err(err) => return LOG.error(format!("spectated game {path} not saved: {err}")),
        }
        let game = self.kept.lock().unwrap().get(path).cloned();
        if let Some(game) = game {
            game.add_fighters().await;
        }
    }

    async fn add(&self, clip: &SavedClip) -> Result<(), String> {
        // (Room watch's files are named by the game's uid, so a file is always the same game; the spectate cache's
        // names come again for other games.)
        let room_watch_dir = self.deps.room_watch_dir.as_ref().map(|dir| dir()).unwrap_or_default();
        let watched = is_inside(&clip.path, &room_watch_dir);
        let spectated = watched || is_inside(&clip.path, &(self.deps.spectate_dir)());
        // (A watched game's clips handed over again, by a launcher started while the game still runs: kept once.)
        let again = |c: &ManualClip| {
            c.source.as_deref() == Some(clip.path.as_str()) && c.start_frame == clip.start_frame && c.end_frame == clip.end_frame
        };
        if watched && (self.deps.clips)().iter().any(again) {
            return Ok(());
        }
        let file = if spectated { self.keep(&clip.path, watched).await? } else { clip.path.clone() };
        let known = (self.deps.clips)().iter().any(|c| c.path == file && c.start_frame == clip.start_frame && c.end_frame == clip.end_frame);
        if known {
            return Ok(());
        }
        let header = header_of(&file).await?;
        let players: Vec<HighlightPlayer> = header
            .meta
            .players
            .iter()
            .map(|p| HighlightPlayer {
                port: p.port,
                display_name: p.display_name.clone(),
                connect_code: p.connect_code.clone(),
                character_id: p.character_id,
                costume: p.costume,
                team_id: p.team_id,
            })
            .collect();
        let date = match &header.meta.start_time {
            Some(start_time) => start_time.clone(),
            None => {
                let path = file.clone();
                off_thread(move || Ok(replay_date(&path))).await?
            }
        };
        let saved = ManualClip {
            path: file.clone(),
            start_frame: clip.start_frame,
            end_frame: clip.end_frame,
            saved_at: js_date::to_iso_string(ppo_common::js::date_now()).unwrap_or_default(),
            date,
            players,
            is_teams: header.meta.is_teams,
            recorder_port: if spectated { None } else { header.meta.recorder_port },
            stage_id: Some(header.meta.stage_id),
            game_build: Some(header.meta.game_build.clone()),
            spectated: spectated.then_some(true),
            source: spectated.then(|| clip.path.clone()),
        };
        // (From the settings as they are now: the player may have removed one meanwhile.)
        let mut clips = (self.deps.clips)();
        clips.push(saved);
        (self.deps.save)(clips).await?;
        LOG.info(format!(
            "manual clip kept: frames {}-{} of {file}",
            js::number_to_string(clip.start_frame),
            js::number_to_string(clip.end_frame)
        ));
        Ok(())
    }

    /// The kept copy of the spectated game `source`, as far as it has come (`watched`: room watch's).
    async fn keep(&self, source: &str, watched: bool) -> Result<String, String> {
        let known = self.kept.lock().unwrap().get(source).cloned();
        let game = match known {
            Some(game) => game,
            None => {
                // (A watched game's copy made in an earlier launcher run, which another clip of it is in: the same copy.)
                let mut dest = if watched {
                    (self.deps.clips)().into_iter().find(|c| c.source.as_deref() == Some(source)).map(|c| c.path).filter(|path| !path.is_empty())
                } else {
                    None
                };
                let mut whole = false;
                if dest.is_none() {
                    let header = header_of(source).await?;
                    let folder = node_path::join(&[&(self.deps.replay_dir)(), SPECTATED_FOLDER]);
                    let now = ppo_common::js::date_now();
                    let (name, had) = off_thread(move || {
                        ppo_common::fs_stat::create_dir_all(&folder).map_err(|err| format!("Error: {}", NodeError::from_io(&err, "mkdir", &folder).message))?;
                        Ok(copy_name(&folder, &spectated_name(&header.meta, now), &header.meta))
                    })
                    .await?;
                    dest = Some(name);
                    whole = had;
                }
                let game = Arc::new(KeptGame::new(source.to_string(), dest.unwrap_or_default(), whole));
                self.kept.lock().unwrap().insert(source.to_string(), game.clone());
                game
            }
        };
        game.copy().await?;
        game.follow();
        Ok(game.dest.clone())
    }
}

/// A spectated game the launcher kept: `<Root Replay Folder>/Spectated/<date> <time> Spectated ...`, as
/// [`spectated_name`] and the launcher's Replays page (match_sets.ts) have it.
pub fn is_spectated_file(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    name.get(15..).is_some_and(|rest| rest.starts_with(" Spectated ")) && name.as_bytes()[..4].iter().all(u8::is_ascii_digit)
}

/// `file` is in `dir` (or below).
fn is_inside(file: &str, dir: &str) -> bool {
    if dir.is_empty() {
        return false;
    }
    let rel = node_path::relative(&node_path::resolve(&[dir]), &node_path::resolve(&[file]));
    !rel.is_empty() && !rel.starts_with("..") && !node_path::is_absolute(&rel)
}

/// `MODE_LABELS[mode] ?? "Online"` as text: the table is a JavaScript object, so the name of one of
/// every object's own members (which a replay's mode, 16 characters of anything, can be) gives that
/// member's text.
fn mode_label(mode: &str) -> String {
    match mode {
        "ranked" => "Ranked".into(),
        "unranked" => "Unranked".into(),
        "direct" => "Direct".into(),
        "teams" => "Teams".into(),
        "room" => "Room".into(),
        "twos" => "2v2".into(),
        "offline" => "Offline".into(),
        "constructor" => "function Object() { [native code] }".into(),
        "__proto__" => "[object Object]".into(),
        "hasOwnProperty" | "isPrototypeOf" | "propertyIsEnumerable" | "toString" | "valueOf" | "toLocaleString" | "__defineGetter__"
        | "__defineSetter__" | "__lookupGetter__" | "__lookupSetter__" => format!("function {mode}() {{ [native code] }}"),
        _ => "Online".into(),
    }
}

/// A name usable as a file name on every OS (no reserved characters, no trailing dot or space, not
/// too long): ppo-dolphin-base's `render_queue::safe_file_name`, which this crate does not depend on.
fn safe_file_name(name: &str) -> String {
    const MAX_NAME: i64 = 150;
    let mut cleaned = String::with_capacity(name.len());
    let mut in_space = false;
    for c in name.chars().filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\u{0}'..='\u{1f}')) {
        if ppo_common::js::is_white_space(c) {
            if !in_space {
                cleaned.push(' ');
            }
            in_space = true;
        } else {
            cleaned.push(c);
            in_space = false;
        }
    }
    let cut = ppo_common::js::slice(cleaned.trim_matches(' '), 0, Some(MAX_NAME));
    let cleaned = cut.trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        "Highlight".into()
    } else {
        cleaned.into()
    }
}

/// [`spectated_name`] with local time in `tz`.
pub fn spectated_name_in(meta: &ReplayMeta, now: f64, tz: &Tz) -> String {
    let t = match meta.start_time.as_deref() {
        Some(start_time) if !start_time.is_empty() => js_date::date_parse(start_time, tz),
        _ => now,
    };
    let when = if t.is_nan() { now } else { t };
    let stamp = match js_date::local_fields(when, tz) {
        Some(f) => format!("{}-{:02}-{:02} {:02}{:02}", f.year, f.month + 1, f.date, f.hours, f.minutes),
        // (`now` is a time.)
        None => "NaN-NaN-NaN NaNNaN".into(),
    };
    let who: Vec<String> = meta
        .players
        .iter()
        .map(|p| {
            if !p.display_name.is_empty() {
                p.display_name.clone()
            } else if !p.connect_code.is_empty() {
                p.connect_code.clone()
            } else {
                format!("P{}", p.port)
            }
        })
        .collect();
    let who = who.join(" vs ");
    let name = format!(
        "{stamp} Spectated {} G{}{}",
        mode_label(&meta.mode),
        meta.game_index.max(1),
        if who.is_empty() { String::new() } else { format!(" - {who}") }
    );
    safe_file_name(&name)
}

/// A kept spectated game's name, as Dolphin names replays (ReplayRecorder.cpp's FileStem, without
/// the characters): "2026-10-24 1530 Spectated Ranked G1 - Alice vs Bob". `now`: ms since 1970.
pub fn spectated_name(meta: &ReplayMeta, now: f64) -> String {
    spectated_name_in(meta, now, &js_date::local_zone())
}

/// Where a copy of the game `meta` goes: `<folder>/<stem>.brep`, or ` (2)`, ` (3)`... when another file has the name.
/// True: that file is this game already, whole (kept before the launcher restarted, or watched in Multiview too).
fn copy_name(folder: &str, stem: &str, meta: &ReplayMeta) -> (String, bool) {
    let mut n = 1u64;
    loop {
        let name = if n > 1 { format!("{stem} ({n}).brep") } else { format!("{stem}.brep") };
        let file = node_path::join(&[folder, &name]);
        if ppo_common::fs_stat::metadata(&file).is_err() {
            return (file, false);
        }
        let same = |other: &ReplayMeta| {
            !meta.match_id.is_empty() && other.match_id == meta.match_id && other.game_index == meta.game_index && other.start_time == meta.start_time
        };
        if has_trailer(&file) && read_replay_header(&file).is_ok_and(|header| same(&header.meta)) {
            return (file, true);
        }
        n += 1;
    }
}

/// Replay files (Core/Rollback/ReplayFile.h): the header's size at +12, chunks of a 20-byte header
/// and their stored bytes (+8), then the trailer.
const CHUNK_HEADER_SIZE: u64 = 20;
const TRAILER_SIZE: usize = 16;

/// The last bytes of a replay file are its trailer: the game ended and all of it is there.
fn is_trailer(t: &[u8]) -> bool {
    &t[..4] == b"BRPT" && u32::from_le_bytes([t[12], t[13], t[14], t[15]]) == crc32(&t[..12])
}

/// [`is_trailer`] of the file `path`, reading no more of it.
fn has_trailer(path: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> std::io::Result<[u8; TRAILER_SIZE]> {
        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::End(-(TRAILER_SIZE as i64)))?;
        let mut t = [0u8; TRAILER_SIZE];
        file.read_exact(&mut t)?;
        Ok(t)
    };
    read().is_ok_and(|t| is_trailer(&t))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WholeLength {
    pub length: usize,
    pub complete: bool,
}

/// How much of a replay file that may still be written is whole: all of it with its trailer, else
/// up to its last whole chunk.
pub fn whole_length(data: &[u8]) -> WholeLength {
    let u32_at = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    if data.len() >= TRAILER_SIZE {
        if is_trailer(&data[data.len() - TRAILER_SIZE..]) {
            return WholeLength { length: data.len(), complete: true };
        }
    }
    if data.len() < 16 {
        return WholeLength { length: 0, complete: false };
    }
    let len = data.len() as u64;
    let mut at = u32_at(12) as u64;
    if at > len {
        return WholeLength { length: 0, complete: false };
    }
    while at + CHUNK_HEADER_SIZE <= len {
        let next = at + CHUNK_HEADER_SIZE + u32_at(at as usize + 8) as u64;
        if next > len {
            break;
        }
        at = next;
    }
    WholeLength { length: at as usize, complete: false }
}

struct Copied {
    /// Bytes of the copy, -1 before the first.
    copied: i64,
    complete: bool,
    changed_at: Instant,
    /// The source's size at the last look (a look that finds it the same reads nothing).
    seen: Option<u64>,
    /// The source's first bytes (its header, with the game's id) as copied: a source that still starts with them is
    /// the same game, and only what came after the copy is read and appended.
    head: Vec<u8>,
    /// The copy has its fighter memory, or can't get it: not looked at again.
    fighters: bool,
}

/// One look at a spectated game's file: how much of it is whole, its size then, and its first bytes.
struct Look {
    whole: WholeLength,
    size: u64,
    head: Vec<u8>,
}

/// How many of a source's first bytes tell it is still the game copied (the replay header's fixed part).
const HEAD_BYTES: usize = 32;

/// Copies what is new of `source` (a spectated game's replay, which only grows at its end) into `dest` (the copy, whole
/// up to `copied` bytes): nothing when its size is `seen`; the whole chunks after `copied` appended when `dest` is that
/// long and `source` still starts with `head`; otherwise its whole part written over `dest` as at first. `None`: the
/// source is gone. Every 5 s while a game is followed, this read and wrote the whole file before (board card,
/// 2026-12-15: the bytes written grew with the square of the game's length).
fn copy_more(source: &str, dest: &str, copied: i64, seen: Option<u64>, head: &[u8]) -> Result<Option<Look>, String> {
    let write_error = |err: std::io::Error| format!("Error: {}", NodeError::from_io(&err, "open", dest).message);
    let Ok(size) = ppo_common::fs_stat::metadata(source).map(|m| m.len()) else {
        return Ok(None);
    };
    if copied > 0 && seen == Some(size) {
        return Ok(Some(Look { whole: WholeLength { length: copied as usize, complete: false }, size, head: head.to_vec() }));
    }
    if copied > 0 && size >= copied as u64 && ppo_common::fs_stat::metadata(dest).is_ok_and(|m| m.len() == copied as u64) {
        if let Some((tail, from)) = read_after(source, copied as u64, head) {
            let whole = whole_after(&tail, from, copied as u64);
            if whole.length as i64 > copied {
                use std::io::Write;
                let more = &tail[(copied as u64 - from) as usize..(whole.length as u64 - from) as usize];
                let mut file = std::fs::OpenOptions::new().append(true).open(dest).map_err(write_error)?;
                file.write_all(more).map_err(write_error)?;
            }
            return Ok(Some(Look { whole, size: from + tail.len() as u64, head: head.to_vec() }));
        }
    }
    let Ok(data) = std::fs::read(source) else {
        // (Gone: the launcher cleared it. The copy is what came.)
        return Ok(None);
    };
    let whole = whole_length(&data);
    // The copy's own first bytes: the source's when it is written now, else what was copied before.
    let mut head = head.to_vec();
    if whole.length as i64 > copied {
        std::fs::write(dest, &data[..whole.length]).map_err(write_error)?;
        head = data[..whole.length.min(HEAD_BYTES)].to_vec();
    }
    Ok(Some(Look { whole, size: data.len() as u64, head }))
}

/// `source` from `copied` on (from its trailer's place when that is earlier), and where that read starts; `None` when
/// it can't be read so, or no longer starts with `head` (another game in its place).
fn read_after(source: &str, copied: u64, head: &[u8]) -> Option<(Vec<u8>, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    if head.len() < HEAD_BYTES {
        return None;
    }
    let mut file = std::fs::File::open(source).ok()?;
    let mut now = vec![0u8; head.len()];
    file.read_exact(&mut now).ok()?;
    if now != head {
        return None;
    }
    let size = ppo_common::fs_stat::file_len(&file).ok()?;
    if size < copied {
        return None;
    }
    let from = copied.min(size.saturating_sub(TRAILER_SIZE as u64));
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut tail = Vec::new();
    file.take(size - from).read_to_end(&mut tail).ok()?;
    (from + tail.len() as u64 >= copied).then_some((tail, from))
}

/// [`whole_length`] of a file whose bytes from `from` on are `tail` and whose first `copied` bytes were whole (a chunk's
/// end): all of it with its trailer, else up to its last whole chunk.
fn whole_after(tail: &[u8], from: u64, copied: u64) -> WholeLength {
    let len = from + tail.len() as u64;
    if tail.len() >= TRAILER_SIZE {
        if is_trailer(&tail[tail.len() - TRAILER_SIZE..]) {
            return WholeLength { length: len as usize, complete: true };
        }
    }
    let mut at = copied;
    while at + CHUNK_HEADER_SIZE <= len {
        let i = (at - from + 8) as usize;
        let next = at + CHUNK_HEADER_SIZE + u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]) as u64;
        if next > len {
            break;
        }
        at = next;
    }
    WholeLength { length: at as usize, complete: false }
}

/// A spectated game's copy, taken again while its file grows.
struct KeptGame {
    source: String,
    dest: String,
    state: tokio::sync::Mutex<Copied>,
    /// The follow timer's number, 0 for none.
    timer: AtomicU64,
    timers: AtomicU64,
}

impl KeptGame {
    /// `complete`: `dest` has the whole game already.
    fn new(source: String, dest: String, complete: bool) -> Self {
        KeptGame {
            source,
            dest,
            state: tokio::sync::Mutex::new(Copied { copied: -1, complete, changed_at: Instant::now(), seen: None, head: Vec::new(), fighters: false }),
            timer: AtomicU64::new(0),
            timers: AtomicU64::new(0),
        }
    }

    /// (What it fails with is `String(err)`: the copy could not be written.)
    async fn copy(&self) -> Result<(), String> {
        let mut state = self.state.lock().await;
        if state.complete {
            return Ok(());
        }
        let (source, dest, copied, seen, head) = (self.source.clone(), self.dest.clone(), state.copied, state.seen, state.head.clone());
        let done = off_thread(move || copy_more(&source, &dest, copied, seen, &head)).await?;
        let Some(Look { whole, size, head }) = done else {
            self.stop();
            return Ok(());
        };
        state.seen = Some(size);
        state.head = head;
        if whole.length as i64 > state.copied {
            state.copied = whole.length as i64;
            state.changed_at = Instant::now();
        }
        if whole.complete {
            state.complete = true;
            self.stop();
        }
        Ok(())
    }

    /// The whole copy gets the fighter memory the playback game wrote (fighter_memory.rs). None from a playback game
    /// from before it did, or from one whose game came apart from the recording: the copy stays as it is.
    async fn add_fighters(&self) {
        let mut state = self.state.lock().await;
        if !state.complete || state.fighters {
            return;
        }
        let (fighters, unfinished) = (fighters_path(&self.source), unfinished_path(&self.source));
        let there = |path: &str| ppo_common::fs_stat::metadata(path).is_ok();
        let until = Instant::now() + FIGHTERS_WAIT;
        while !there(&fighters) && there(&unfinished) && Instant::now() < until {
            tokio::time::sleep(FIGHTERS_LOOK).await;
        }
        if !there(&fighters) {
            return;
        }
        let dest = self.dest.clone();
        let added = off_thread(move || {
            let read = |path: &str| std::fs::read(path).map_err(|err| format!("Error: {}", NodeError::from_io(&err, "open", path).message));
            let game = read(&dest)?;
            if has_fighters(&game) {
                return Ok(false);
            }
            let whole = with_fighters(&game, &read(&fighters)?).map_err(str::to_owned)?;
            // (Renamed over the copy: the replay index never reads half of one.)
            ppo_common::write_file_atomic::write_file_atomic(&dest, Some(&whole), false).map_err(|err| format!("Error: {}", err.message))?;
            Ok(true)
        })
        .await;
        state.fighters = true;
        match added {
            Ok(true) => LOG.info(format!("spectated game's fighter memory added: {}", self.dest)),
            Ok(false) => {}
            Err(err) => LOG.warn(format!("no fighter memory for {}: {err}", self.dest)),
        }
    }

    fn follow(self: &Arc<Self>) {
        if self.timer.load(Ordering::SeqCst) != 0 {
            return;
        }
        let game = self.clone();
        tokio::spawn(async move {
            if game.state.lock().await.complete {
                return;
            }
            let id = game.timers.fetch_add(1, Ordering::SeqCst) + 1;
            if game.timer.compare_exchange(0, id, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                return;
            }
            let period = Duration::from_millis(FOLLOW_MS);
            let mut ticks = tokio::time::interval_at(Instant::now() + period, period);
            // (A tick that comes while a copy is being made is left out.)
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                if game.timer.load(Ordering::SeqCst) != id {
                    return;
                }
                if game.state.lock().await.changed_at.elapsed() > Duration::from_millis(FOLLOW_IDLE_MS) {
                    game.stop();
                    return;
                }
                if let Err(err) = game.copy().await {
                    LOG.warn(format!("kept spectated game {}: {err}", game.dest));
                }
            }
        });
    }

    fn stop(&self) {
        self.timer.store(0, Ordering::SeqCst);
    }
}
