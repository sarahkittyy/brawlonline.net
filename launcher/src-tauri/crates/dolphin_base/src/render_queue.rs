//! Rendering highlights and clips to video (docs/design/highlights.md §5). A queue of jobs, one
//! file each, rendered one after another by a render Dolphin (DolphinManager: the playback Dolphin
//! started with `-b --render`, no window, its own User folder) through the comm file's `render`
//! mode (Dolphin's ReplayPlayback.h). The Dolphin stays open between jobs that need the same one
//! (the same Project+ release and music), so a next clip of the same replay goes on in its match.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::{move_tree, ClipResolution, HighlightPlayItem, MoveTreeOptions};
use crate::js::{date_now, is_js_whitespace, js_trim, json_stringify, JsNumber};
use crate::mp4_concat::concat_mp4;
use crate::node_path;
use crate::room_handoff::{default_now, default_sleep, NowFn, SleepFn};
use crate::types::{
    RenderJobInfo, RenderJobState, ReplayCommunicationMode, ReplayPlaybackState, ReplayPlaybackStatus, ReplayQueueItem,
};
use futures::future::BoxFuture;
use ppo_core::Scope;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

const LOG: Scope = Scope::new("dolphin/render");

/// How often the render Dolphin's status is read.
const POLL_MS: u64 = 250;
/// A render whose Dolphin says nothing new for this long is given up (a hung boot, a replay that never starts).
const STALL_MS: i64 = 3 * 60_000;
/// What a fast-forwarded frame costs against a rendered one: the render Dolphin presents one in 30
/// of them and encodes none (measured 2026-10-21: ~600 a second against ~200 here).
const SEEK_FRAME_COST: f64 = 1.0 / 3.0;
const MAX_NAME: usize = 150;

/// What renders jobs: the render Dolphin for one key (DolphinManager.launchRenderDolphin), started by its first `play`.
pub trait RenderDolphin: Send + Sync {
    /// Plays a request (`ReplayCommunication`) given as an ordered object: its keys
    /// in that literal's order (`mode, output, height, queue, commandId, playAnyway`), which is the
    /// comm file's.
    fn play(&self, comm: serde_json::Map<String, serde_json::Value>) -> BoxFuture<'_, DolphinResult<()>>;
    fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>>;
    fn is_open(&self) -> bool;
    fn close(&self) -> BoxFuture<'_, DolphinResult<()>>;
}

/// What a render Dolphin is started with: one Project+ release's card, music, the video's height.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderKey {
    pub release: Option<String>,
    pub music: bool,
    pub play_anyway: bool,
    pub resolution: ClipResolution,
}

/// A piece of a file: the clips (in order) of one Project+ release.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderJobPiece {
    pub release: Option<String>,
    pub items: Vec<HighlightPlayItem>,
}

/// One file: its clips in pieces, each piece the clips (in order) of one Project+ release (a Dolphin
/// plays one release's card); a file of several pieces is rendered piece by piece and joined into
/// one (mp4_concat.rs).
#[derive(Debug, Clone, PartialEq)]
pub struct RenderJob {
    /// The file's name, without folder or extension (made safe and unique here). `None` is
    /// the first name of an empty list (`undefined`), which `add` fails on.
    pub name: Option<String>,
    pub music: bool,
    pub play_anyway: bool,
    pub resolution: ClipResolution,
    pub pieces: Vec<RenderJobPiece>,
    /// A whole match (RenderRequest.wholeMatch).
    pub whole_match: Option<bool>,
}

fn job_items(job: &RenderJob) -> Vec<HighlightPlayItem> {
    job.pieces.iter().flat_map(|p| p.items.iter().cloned()).collect()
}

pub type RenderLaunchFn = Box<dyn Fn(RenderKey) -> BoxFuture<'static, DolphinResult<Arc<dyn RenderDolphin>>> + Send + Sync>;
pub type RenderConcatFn = Arc<dyn Fn(Vec<String>, String) -> BoxFuture<'static, DolphinResult<()>> + Send + Sync>;

pub struct RenderQueueDeps {
    pub launch: RenderLaunchFn,
    pub folder: Box<dyn Fn() -> String + Send + Sync>,
    pub emit: Box<dyn Fn(RenderJobInfo) + Send + Sync>,
    pub now: Option<NowFn>,
    pub sleep: Option<SleepFn>,
    /// Joins a file's pieces (mp4_concat.rs; tests give another).
    pub concat: Option<RenderConcatFn>,
}

/// A name usable as a file name on every OS: no reserved characters, no trailing dot or space, not too long.
pub fn safe_file_name(name: &str) -> String {
    let mut cleaned = String::new();
    let mut in_space = false;
    for c in name.chars() {
        if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c <= '\u{1f}' {
            continue;
        }
        if is_js_whitespace(c) {
            if !in_space {
                cleaned.push(' ');
            }
            in_space = true;
        } else {
            cleaned.push(c);
            in_space = false;
        }
    }
    // (`slice(0, MAX_NAME)` counts UTF-16 units: a pair cut in two is U+FFFD here, as in the file's
    // name Node gives the system.)
    let units: Vec<u16> = js_trim(&cleaned).encode_utf16().take(MAX_NAME).collect();
    let cut = String::from_utf16_lossy(&units);
    let cleaned = cut.trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        "Highlight".to_string()
    } else {
        cleaned.to_string()
    }
}

/// How far a job is (0..1), from its Dolphin's status: each clip a share, split between the
/// fast-forward to it (from `seekFrom`, which stays while the clip plays) and the clip itself by what
/// their frames cost. (A job's first clip is the long one: its fast-forward runs from the match's
/// start; the next ones go on from there or from a keyframe.)
pub fn render_progress(status: Option<&ReplayPlaybackStatus>, clips: f64) -> f64 {
    let Some(status) = status else { return 0.0 };
    if clips <= 0.0 {
        return 0.0;
    }
    if status.state == Some(ReplayPlaybackState::Ended) {
        return 1.0;
    }
    // (`x ?? d` keeps any value that is not null or undefined, and every use of it is arithmetic or
    // `Math.min`/`Math.max`, which take its ToNumber: a text, a boolean, a list. Where `from` is
    // `start` itself, `start > from` compares a value with itself, false as for the numbers.)
    let number = |key: &str, or: f64| status_number(status, key).unwrap_or(or);
    let index = math_min(math_max(number("index", 0.0), 0.0), clips - 1.0);
    // (Rendered clips are done whatever the state says: the next one may not have started.)
    let rendered = math_min(number("rendered", 0.0), clips);
    if rendered > index {
        return rendered / clips;
    }
    let frame = number("frame", -1.0);
    let start = number("clipStart", 0.0);
    let end = math_max(number("clipEnd", start), start);
    let from = match status_number(status, "seekFrom") {
        Some(seek_from) if seek_from >= 0.0 => math_min(seek_from, start),
        _ => start,
    };
    let seek_cost = (start - from) * SEEK_FRAME_COST;
    let clip_cost = math_max(end - start, 1.0);
    let clamp = |x: f64| math_min(1.0, math_max(0.0, x));
    let mut part = 0.0;
    if status.state == Some(ReplayPlaybackState::Seeking) && start > from {
        part = (seek_cost * clamp((frame - from) / (start - from))) / (seek_cost + clip_cost);
    } else if status.state == Some(ReplayPlaybackState::Playing) {
        part = (seek_cost + clip_cost * clamp((frame - start) / clip_cost)) / (seek_cost + clip_cost);
    }
    math_min(1.0, (index + part) / clips)
}

/// `status[key]` as JavaScript's arithmetic takes it, `None` when it is null or undefined: a number
/// as it is, a boolean as 0 or 1, a text as `Number(text)`, a list as `Number` of its joined text
/// (`[]` 0, `[7]` 7, `[1, 2]` NaN), an object NaN.
fn status_number(status: &ReplayPlaybackStatus, key: &str) -> Option<f64> {
    let value = status.raw_field(key)?;
    Some(match &value {
        serde_json::Value::Null => return None,
        serde_json::Value::Bool(b) => f64::from(u8::from(*b)),
        serde_json::Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        other => crate::js::string_to_number(&crate::types::js_string_of(other)),
    })
}

/// `Math.min(a, b)`: NaN when either is, -0 below +0.
fn math_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else {
        a.min(b)
    }
}

/// `Math.max(a, b)`: NaN when either is, +0 above -0.
fn math_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_negative() {
            b
        } else {
            a
        }
    } else {
        a.max(b)
    }
}

struct Entry {
    info: RenderJobInfo,
    job: Arc<RenderJob>,
    cancelled: bool,
}

/// A render given up: Dolphin writes `<output>.part` and names it `output` once complete (ClipRecorder.h).
async fn remove_output(output: &str) {
    let _ = ppo_common::node_fs::unlink_path(output).await;
    let _ = ppo_common::node_fs::unlink_path(format!("{output}.part")).await;
}

/// Where piece `i` of a file of several is written before they are joined.
fn piece_file(output: &str, i: usize) -> String {
    format!("{output}.piece{}.mp4", i + 1)
}

fn finished(state: RenderJobState) -> bool {
    matches!(state, RenderJobState::Done | RenderJobState::Error | RenderJobState::Cancelled)
}

/// `n.toString(36)` of a whole number that is not negative.
fn to_base36(mut n: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).expect("ASCII")
}

/// How the rendering of a piece ended.
enum PieceEnd {
    Done,
    /// The game crashed, as it did for the replay's players, with clips left: the file holds the first
    /// so many, and the rest need another Dolphin.
    Crashed(usize),
    /// The job was cancelled meanwhile; its Dolphin is closed.
    Cancelled,
}

struct OpenDolphin {
    key: RenderKey,
    d: Arc<dyn RenderDolphin>,
}

struct State {
    entries: Vec<Entry>,
    running: bool,
    dolphin: Option<OpenDolphin>,
    outputs: HashSet<String>,
    next_id: u64,
}

struct Inner {
    deps: RenderQueueDeps,
    state: Mutex<State>,
}

/// The queue. A clone is the same queue. `add` starts the rendering as a task of the tokio
/// runtime it is called in.
#[derive(Clone)]
pub struct RenderQueue {
    inner: Arc<Inner>,
}

impl RenderQueue {
    pub fn new(deps: RenderQueueDeps) -> Self {
        Self {
            inner: Arc::new(Inner {
                deps,
                state: Mutex::new(State { entries: Vec::new(), running: false, dolphin: None, outputs: HashSet::new(), next_id: 1 }),
            }),
        }
    }

    /// A render runs (its Dolphin, unthrottled): the launcher's background work waits.
    pub fn busy(&self) -> bool {
        self.inner.lock().running
    }

    /// Queues `jobs`; their states come as `emit` calls (and from `jobs()`).
    ///
    /// A job without a name (`undefined`) fails in `safeFileName` with JavaScript's TypeError, with what
    /// went before it: the jobs before it are in the queue (unannounced, not started), its own id is
    /// used up, nothing after it is added.
    pub fn add(&self, jobs: Vec<RenderJob>) -> DolphinResult<Vec<RenderJobInfo>> {
        let added: Vec<usize> = {
            let mut state = self.inner.lock();
            let mut added = Vec::new();
            for job in jobs {
                {
                    let items = job_items(&job);
                    let mut paths: Vec<String> = Vec::new();
                    for item in &items {
                        if !paths.contains(&item.path) {
                            paths.push(item.path.clone());
                        }
                    }
                    let id = state.next_id;
                    state.next_id += 1;
                    let Some(name) = job.name.as_deref() else {
                        return Err(DolphinError::named("TypeError", "Cannot read properties of undefined (reading 'replace')"));
                    };
                    let info = RenderJobInfo {
                        job_id: format!("render-{}-{id}", to_base36(date_now().max(0) as u64)),
                        name: safe_file_name(name),
                        output: None,
                        paths,
                        whole_match: job.whole_match == Some(true),
                        clips: JsNumber(items.len() as f64),
                        clip: JsNumber(0.0),
                        music: job.music,
                        resolution: JsNumber(job.resolution as f64),
                        release: job.pieces.first().and_then(|p| p.release.clone()),
                        state: RenderJobState::Queued,
                        progress: JsNumber(0.0),
                        error: None,
                    };
                    state.entries.push(Entry { info, job: Arc::new(job), cancelled: false });
                    added.push(state.entries.len() - 1);
                }
            }
            added
        };
        for &i in &added {
            let info = self.inner.lock().entries[i].info.clone();
            (self.inner.deps.emit)(info);
        }
        self.run();
        let state = self.inner.lock();
        Ok(added.iter().map(|&i| state.entries[i].info.clone()).collect())
    }

    /// Every job of this launcher run, oldest first.
    pub fn jobs(&self) -> Vec<RenderJobInfo> {
        self.inner.lock().entries.iter().map(|e| e.info.clone()).collect()
    }

    /// Stops a job: a queued one never starts; a running one's Dolphin is closed and its file deleted.
    pub fn cancel(&self, job_id: &str) {
        let queued = {
            let mut state = self.inner.lock();
            let Some(i) = state.entries.iter().position(|e| e.info.job_id == job_id) else { return };
            let entry = &mut state.entries[i];
            if entry.cancelled || finished(entry.info.state) {
                return;
            }
            entry.cancelled = true;
            (entry.info.state == RenderJobState::Queued).then_some(i)
        };
        if let Some(i) = queued {
            self.inner.update(i, |info| info.state = RenderJobState::Cancelled);
        }
        // (A running one stops at its next poll.)
    }

    /// The run up to its first wait happens here, in `add`: the first job is
    /// "starting" (and said so) before `add` returns.
    fn run(&self) {
        let first = {
            let mut state = self.inner.lock();
            if state.running {
                return;
            }
            state.running = true;
            state.next_queued()
        };
        if let Ok(i) = first {
            self.inner.emit(i);
        }
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let mut next = first;
            loop {
                match next {
                    Ok(i) => {
                        inner.render(i).await;
                        next = inner.lock().next_queued();
                        if let Ok(i) = next {
                            inner.emit(i);
                        }
                    }
                    Err(open) => {
                        Inner::close(open).await;
                        return;
                    }
                }
            }
        });
    }
}

impl State {
    /// The next job to render, made "starting"; or none: the queue no longer runs, and its
    /// Dolphin is the caller's to close.
    fn next_queued(&mut self) -> Result<usize, Option<OpenDolphin>> {
        match self.entries.iter().position(|e| e.info.state == RenderJobState::Queued && !e.cancelled) {
            Some(i) => {
                self.entries[i].info.state = RenderJobState::Starting;
                Ok(i)
            }
            None => {
                self.running = false;
                Err(self.dolphin.take())
            }
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, i: usize) {
        let info = self.lock().entries[i].info.clone();
        (self.deps.emit)(info);
    }

    fn update(&self, i: usize, change: impl FnOnce(&mut RenderJobInfo)) {
        change(&mut self.lock().entries[i].info);
        self.emit(i);
    }

    fn cancelled(&self, i: usize) -> bool {
        self.lock().entries[i].cancelled
    }

    async fn close(open: Option<OpenDolphin>) {
        if let Some(open) = open {
            if let Err(err) = open.d.close().await {
                LOG.warn(err.to_string());
            }
        }
    }

    async fn close_dolphin(&self) {
        let open = self.lock().dolphin.take();
        Self::close(open).await;
    }

    async fn unique_output(&self, name: &str) -> DolphinResult<String> {
        let folder = (self.deps.folder)();
        crate::node_fs::mkdir_recursive(&folder).await?;
        let mut n = 1u64;
        loop {
            let numbered = if n > 1 { format!(" ({n})") } else { String::new() };
            let file = node_path::join(&[&folder, &format!("{name}{numbered}.mp4")]);
            let exists = ppo_common::fs_stat::metadata_async(&file).await.is_ok();
            {
                let mut state = self.lock();
                if !state.outputs.contains(&file) && !exists {
                    state.outputs.insert(file.clone());
                    return Ok(file);
                }
            }
            n += 1;
        }
    }

    /// (The job is "starting" already: see `State::next_queued`.)
    async fn render(&self, i: usize) {
        let (job, job_id, name) = {
            let state = self.lock();
            let entry = &state.entries[i];
            (entry.job.clone(), entry.info.job_id.clone(), entry.info.name.clone())
        };
        let mut output: Option<String> = None;
        let mut pieces: Vec<String> = Vec::new();
        if let Err(err) = self.render_job(i, &job, &job_id, &name, &mut output, &mut pieces).await {
            let message = err.message;
            LOG.error(format!("Render {job_id} failed: {message}"));
            // A Dolphin that failed a render may be anywhere: the next job starts a new one.
            self.close_dolphin().await;
            if let Some(output) = &output {
                remove_output(output).await;
                for piece in &pieces {
                    remove_output(piece).await;
                }
            }
            if self.cancelled(i) {
                self.update(i, |info| info.state = RenderJobState::Cancelled);
            } else {
                self.update(i, |info| {
                    info.state = RenderJobState::Error;
                    info.error = Some(message);
                });
            }
        }
        if let Some(output) = &output {
            self.lock().outputs.remove(output);
        }
    }

    async fn render_job(
        &self,
        i: usize,
        job: &RenderJob,
        job_id: &str,
        name: &str,
        output_slot: &mut Option<String>,
        pieces: &mut Vec<String>,
    ) -> DolphinResult<()> {
        let items = job_items(job);
        let output = self.unique_output(name).await?;
        *output_slot = Some(output.clone());
        self.update(i, |info| info.output = Some(output.clone()));
        let log = |m: String| LOG.warn(m);
        let mut before = 0;
        let mut left: VecDeque<RenderJobPiece> = job.pieces.iter().cloned().collect();
        let mut several = left.len() > 1;
        let mut p = 0;
        while let Some(piece) = left.pop_front() {
            let file = if several { piece_file(&output, p) } else { output.clone() };
            if several {
                pieces.push(file.clone());
            }
            let key = RenderKey { release: piece.release.clone(), music: job.music, play_anyway: job.play_anyway, resolution: job.resolution };
            p += 1;
            let command_id = format!("{job_id}-{p}");
            match self.render_piece(i, job_id, key, &piece.items, &file, &command_id, before, items.len()).await? {
                PieceEnd::Done => before += piece.items.len(),
                PieceEnd::Crashed(done) => {
                    // The clips left are a piece of their own, joined to this one below.
                    if !several {
                        several = true;
                        let first = piece_file(&output, 0);
                        pieces.push(first.clone());
                        move_tree(&output, &first, MoveTreeOptions { copy_fallback: true, log: Some(&log), ..MoveTreeOptions::default() }).await?;
                    }
                    before += done;
                    left.push_front(RenderJobPiece { release: piece.release.clone(), items: piece.items[done..].to_vec() });
                }
                PieceEnd::Cancelled => {
                    remove_output(&output).await;
                    for piece in pieces.iter() {
                        remove_output(piece).await;
                    }
                    self.update(i, |info| info.state = RenderJobState::Cancelled);
                    return Ok(());
                }
            }
        }
        if !pieces.is_empty() {
            // One movie: the pieces joined (written as .part, then named), then gone.
            let part = format!("{output}.part");
            match &self.deps.concat {
                Some(concat) => concat(pieces.clone(), part.clone()).await?,
                None => concat_mp4(pieces.as_slice(), &part).await?,
            }
            // An antivirus scanning the new file holds it for a while (bug report #499).
            move_tree(&part, &output, MoveTreeOptions { copy_fallback: true, log: Some(&log), ..MoveTreeOptions::default() }).await?;
            for piece in pieces.iter() {
                remove_output(piece).await;
            }
        }
        let size = ppo_common::fs_stat::metadata_async(&output).await.map_or(0, |s| s.len());
        if size == 0 {
            return Err(DolphinError::new("Dolphin finished without writing the video."));
        }
        self.update(i, |info| {
            info.state = RenderJobState::Done;
            info.progress = JsNumber(1.0);
            info.clip = JsNumber(items.len() as f64);
        });
        LOG.info(format!("Rendered {output} ({} clips in {p} pieces, {size} bytes)", items.len()));
        Ok(())
    }

    /// Renders `items` to `file` in the render Dolphin for `key` (`before` of the job's `total` clips
    /// done already, for the progress).
    #[allow(clippy::too_many_arguments)]
    async fn render_piece(
        &self,
        i: usize,
        job_id: &str,
        key: RenderKey,
        items: &[HighlightPlayItem],
        file: &str,
        command_id: &str,
        before: usize,
        total: usize,
    ) -> DolphinResult<PieceEnd> {
        let now = self.deps.now.clone().unwrap_or_else(default_now);
        let sleep = self.deps.sleep.clone().unwrap_or_else(default_sleep);
        let same = self.lock().dolphin.as_ref().and_then(|open| (open.d.is_open() && open.key == key).then(|| open.d.clone()));
        let dolphin = match same {
            Some(dolphin) => dolphin,
            None => {
                self.close_dolphin().await;
                let d = (self.deps.launch)(key.clone()).await?;
                self.lock().dolphin = Some(OpenDolphin { key: key.clone(), d: d.clone() });
                d
            }
        };
        // `{ mode, output, height, queue, commandId, playAnyway }`, in that order.
        let queue: Vec<ReplayQueueItem> = items
            .iter()
            .map(|item| ReplayQueueItem {
                path: item.path.clone(),
                start_frame: Some(item.start_frame),
                end_frame: Some(item.end_frame),
                ..ReplayQueueItem::default()
            })
            .collect();
        let mut comm = serde_json::Map::new();
        comm.insert("mode".into(), serde_json::to_value(ReplayCommunicationMode::Render).expect("a mode is JSON"));
        comm.insert("output".into(), serde_json::Value::String(file.to_string()));
        comm.insert("height".into(), serde_json::to_value(JsNumber(key.resolution as f64)).expect("a number is JSON"));
        comm.insert("queue".into(), serde_json::to_value(queue).expect("a queue is JSON"));
        comm.insert("commandId".into(), serde_json::Value::String(command_id.to_string()));
        // (`playAnyway: key.playAnyway || undefined`: no key in the file when false.)
        if key.play_anyway {
            comm.insert("playAnyway".into(), serde_json::Value::Bool(true));
        }
        dolphin.play(comm).await?;
        let mut last_text = String::new();
        let mut last_change = now();
        let count = items.len() as f64;
        loop {
            if self.cancelled(i) {
                // A render is only given up with its Dolphin.
                self.close_dolphin().await;
                return Ok(PieceEnd::Cancelled);
            }
            if !dolphin.is_open() {
                return Err(DolphinError::new("Dolphin closed while rendering."));
            }
            let status = dolphin.read_status().await?;
            let text = json_stringify(&status);
            if text != last_text {
                last_text = text;
                last_change = now();
            } else if now() - last_change > STALL_MS {
                // (Where it stood, for a bug report: the user sees only the message.)
                LOG.warn(format!("Render {job_id} stalled at {text}"));
                return Err(DolphinError::new("The render stopped making progress."));
            }
            if let Some(status) = status.as_ref().filter(|s| s.command_id.as_deref() == Some(command_id)) {
                if status.state == Some(ReplayPlaybackState::Error) {
                    // `new Error(status.error || "...")`: a truthy error of any type, as text.
                    let error = status.raw_field("error").filter(|e| crate::types::js_truthy(Some(e)));
                    return Err(DolphinError::new(error.map_or_else(|| "Dolphin could not render it.".to_string(), |e| crate::types::js_string_of(&e))));
                }
                if status.state == Some(ReplayPlaybackState::Ended) {
                    if status.raw_field("hung").is_some_and(|h| h == serde_json::Value::Bool(true)) {
                        // Its game stands still for good: whatever comes next needs a new one.
                        self.close_dolphin().await;
                        let done = status_number(status, "rendered").unwrap_or(0.0).max(0.0) as usize;
                        if done > 0 && done < items.len() {
                            LOG.warn(format!("Render {job_id}: the game crashed in clip {done} of {}; the rest in another Dolphin", items.len()));
                            return Ok(PieceEnd::Crashed(done));
                        }
                    }
                    return Ok(PieceEnd::Done);
                }
                let progress = (before as f64 + render_progress(Some(status), count) * count) / total as f64;
                let index = status_number(status, "index").unwrap_or(0.0);
                let rendered = status_number(status, "rendered").unwrap_or(0.0);
                let clip = before as f64 + math_min(count, math_max(index, rendered) + 1.0);
                let changed = {
                    let state = self.lock();
                    let info = &state.entries[i].info;
                    info.state != RenderJobState::Rendering || (progress - info.progress.get()).abs() >= 0.005 || clip != info.clip.get()
                };
                if changed {
                    self.update(i, |info| {
                        info.state = RenderJobState::Rendering;
                        info.progress = JsNumber(progress);
                        info.clip = JsNumber(clip);
                    });
                }
            }
            sleep(POLL_MS).await;
        }
    }
}
