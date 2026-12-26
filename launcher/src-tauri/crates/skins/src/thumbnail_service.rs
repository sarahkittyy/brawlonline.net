//! Library skins' thumbnails made by the game (docs/design/skins-library.md §5): the render Dolphin
//! plays the preview match (preview_replay.rs) on a stage that draws nothing, with the skins in
//! extra slots of the card overlay, the background cleared to a key colour and the fighter
//! standing still; each skin is picked in turn and the first picture after its swap is keyed into
//! a PNG (thumbnails.rs). Thumbnails asked for last are made first (the page asks for the tiles
//! it shows), a batch to one Dolphin start.

use crate::card_overlay::{write_card_overlay, CardFile};
use crate::extra_slots::{overlay_files, place, read_fighter, SkinData, SlotRequest, PPLUS_ROOT};
use crate::import::encode_png;
use crate::library::{on_some_cores, sha256_hex, ImportResult, Library, PPLUS};
use crate::preview_replay::{build_preview_replay, PreviewSetup, PREVIEW_LOOP_FROM, PREVIEW_STAGES};
use crate::thumbnails::{blank_stage, decode_jpeg, key_frame, take_part, ThumbCache, CACHE_BYTES, KEY, THUMB_STAGE_FILES};
use futures::FutureExt;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_base::types::ReplayPlaybackState;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LOG: Scope = Scope::new("skins/thumbs");

/// Skins to one Dolphin start (each about 0.7 s after the first's ~5 s).
const BATCH: usize = 24;
/// The match must be showing by then.
const START_TIMEOUT: Duration = Duration::from_secs(90);
/// A skin's picture must come by then after its pick.
const PICK_TIMEOUT: Duration = Duration::from_secs(8);
/// A pause in the picture this long is the swap's hold (core PreviewSwapStart): the next frame is
/// the new fighter, standing.
const HOLD: Duration = Duration::from_millis(250);
/// The picture asked for (the fighter about 290 px tall), and frames a second of it: well over one to a [`HOLD`].
const VIEW: (u32, u32) = (1280, 720);
const VIEW_FPS: u32 = 60;
/// Without chroma subsampling (LiveView: above 90), so the key's edge stays sharp.
const VIEW_QUALITY: u32 = 95;

/// How often to look whether the render Dolphin is free again.
const BUSY_POLL: Duration = Duration::from_millis(500);

/// What the match starts with: Mario, or Fox when the first skin is Mario's (gmCharacterKind).
const WARM_UP: [u32; 2] = [0x00, 0x07];

/// The render Dolphin for thumbnails, reading the card through `overlay`, drawing at least so many lines.
pub type LaunchThumbs = Arc<dyn Fn(CardOverlay, u32) -> Arc<dyn RenderDolphin> + Send + Sync>;

pub struct ThumbDeps {
    /// `<userData>`.
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    pub launch: LaunchThumbs,
    /// The render Dolphin is another's now (a video being made, the live preview): wait.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A thumbnail made (its PNG) or that could not be (`None`).
    pub on_ready: Arc<dyn Fn(String, Option<Vec<u8>>) + Send + Sync>,
}

pub struct ThumbnailService {
    deps: ThumbDeps,
    cache: ThumbCache,
    queue: Mutex<VecDeque<String>>,
    /// Ones that could not be made (not asked again until the launcher starts again).
    failed: Mutex<std::collections::HashSet<String>>,
    /// Ones whose picture did not come, to be tried once more ([`Self::try_again`]).
    again: Mutex<std::collections::HashSet<String>>,
    running: AtomicBool,
    runs: AtomicU64,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The stage's files drawing nothing, made once per card file:
/// `<thumbs>/stage/<sha256 of the card's file>.pac`.
fn stage_files(vol: &Fat32Volume, dir: &Path) -> Result<Vec<CardFile>, String> {
    let stages = format!("{PPLUS_ROOT}/pf/stage/melee");
    let entry = vol.lookup(&stages).map_err(|e| e.to_string())?.ok_or("no stages on the card")?;
    let mut files = Vec::new();
    for e in vol.list_dir(entry.first_cluster).map_err(|e| e.to_string())? {
        let name = e.name.to_uppercase();
        if !name.starts_with(THUMB_STAGE_FILES) || !name[THUMB_STAGE_FILES.len()..].starts_with("_0") {
            continue;
        }
        let path = format!("{stages}/{}", e.name);
        let data = vol.read_file(&path).map_err(|e| e.to_string())?;
        files.push(CardFile { path, data });
    }
    on_some_cores(&files, |_, file| {
        let kept = dir.join(format!("{}.pac", sha256_hex(&file.data)));
        let data = match std::fs::read(&kept) {
            Ok(b) => b,
            Err(_) => {
                let (b, _) = blank_stage(&file.data)?;
                ppo_common::fs_stat::create_dir_all(dir).map_err(|e| e.to_string())?;
                // (Whole or not at all: a half-written one would be read ever after.)
                let tmp = kept.with_extension("tmp");
                std::fs::write(&tmp, &b).and_then(|()| std::fs::rename(&tmp, &kept)).map_err(|e| e.to_string())?;
                b
            }
        };
        Ok(CardFile { path: file.path.clone(), data })
    })
    .into_iter()
    .collect()
}

/// One picture of a batch, its costume placed on the card.
#[derive(Debug, Clone)]
struct Shot {
    sha256: String,
    kind: u32,
    slot: u32,
    file_no: u32,
}

/// How a batch ended: gone through, or stopped with some of it left for another Dolphin.
enum Done {
    All,
    Stopped,
}

/// A batch's skins the page was told about, and how many of them were made.
#[derive(Default)]
struct Told {
    shas: BTreeSet<String>,
    made: usize,
}

/// The live view's frames as they come. Read on a task of their own: Dolphin hangs up on a viewer that takes
/// nothing for a second (LiveView.cpp), and a picture takes a while to decode and to key.
struct Frames {
    from: tokio::sync::mpsc::UnboundedReceiver<(Instant, Vec<u8>)>,
    /// No more come: Dolphin closed or hung up.
    ended: bool,
}

impl Frames {
    async fn open(port: u64) -> Result<Frames, String> {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port as u16)).await.map_err(|e| e.to_string())?;
        stream.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.map_err(|e| e.to_string())?;
        let (to, from) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut chunk = vec![0u8; 1 << 16];
            loop {
                let n = tokio::select! {
                    n = stream.read(&mut chunk) => n.unwrap_or(0),
                    () = to.closed() => return,
                };
                if n == 0 {
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
                while let Some(part) = take_part(&mut buf) {
                    let _ = to.send((Instant::now(), part));
                }
            }
        });
        Ok(Frames { from, ended: false })
    }

    /// The next frame and when it came, or none by `deadline`.
    async fn next(&mut self, deadline: Instant) -> Option<(Instant, Vec<u8>)> {
        let left = deadline.checked_duration_since(Instant::now())?;
        let frame = tokio::time::timeout(left, self.from.recv()).await.ok()?;
        self.ended = frame.is_none();
        frame
    }

    /// The first frame after the picture's hold (a swap), from now.
    async fn after_hold(&mut self, deadline: Instant) -> Option<Vec<u8>> {
        // (Frames of before are not looked at.)
        while self.from.try_recv().is_ok() {}
        let mut last = Instant::now();
        loop {
            let (at, frame) = self.next(deadline).await?;
            if at.duration_since(last) >= HOLD {
                return Some(frame);
            }
            last = at;
        }
    }
}

impl ThumbnailService {
    pub fn new(deps: ThumbDeps) -> Arc<ThumbnailService> {
        let cache = ThumbCache::new(deps.user_data.join("skins").join("thumbs"), CACHE_BYTES);
        Arc::new(ThumbnailService {
            deps,
            cache,
            queue: Mutex::new(VecDeque::new()),
            failed: Mutex::new(Default::default()),
            again: Mutex::new(Default::default()),
            running: AtomicBool::new(false),
            runs: AtomicU64::new(0),
        })
    }

    /// A thumbnail made before (PNG).
    pub fn cached(&self, sha256: &str) -> Option<Vec<u8>> {
        self.cache.get(sha256)
    }

    /// A removed skin's thumbnail goes too.
    pub fn forget(&self, sha256: &str) {
        self.cache.remove(sha256);
    }

    /// Empties the cache (not while thumbnails are being made: they are written there).
    pub fn clear(&self) {
        if !self.running.load(Ordering::SeqCst) {
            let _ = std::fs::remove_dir_all(self.cache.dir());
        }
    }

    /// Skins just added: their thumbnails are made now, so they are there once the page shows them.
    pub fn added(self: &Arc<Self>, result: &ImportResult) {
        let shas: Vec<String> = result.added.iter().filter(|s| s.checks.usable()).map(|s| s.sha256.clone()).collect();
        self.request(&shas);
    }

    /// Makes the thumbnails of `shas` not made yet, these first (in their order): each comes
    /// through `on_ready`. Answers the ones already made.
    pub fn request(self: &Arc<Self>, shas: &[String]) -> BTreeMap<String, Vec<u8>> {
        let mut have = BTreeMap::new();
        let mut wanted = Vec::new();
        for sha in shas {
            match self.cache.get(sha) {
                Some(png) => {
                    have.insert(sha.clone(), png);
                }
                None if !self.failed.lock().unwrap().contains(sha) => wanted.push(sha.clone()),
                None => {}
            }
        }
        if !wanted.is_empty() {
            let mut q = self.queue.lock().unwrap();
            q.retain(|s| !wanted.contains(s));
            for sha in wanted.into_iter().rev() {
                q.push_front(sha);
            }
        }
        self.start();
        have
    }

    /// Nothing is left to make.
    fn idle(&self) -> bool {
        self.queue.lock().unwrap().is_empty()
    }

    fn start(self: &Arc<Self>) {
        if !self.idle() && !self.running.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            tokio::spawn(async move { me.work().await });
        }
    }

    async fn work(self: Arc<Self>) {
        loop {
            self.drain().await;
            self.running.store(false, Ordering::SeqCst);
            // (One asked for while it stopped.)
            if self.idle() || self.running.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    }

    async fn drain(&self) {
        loop {
            if self.idle() {
                break;
            }
            if (self.deps.busy)() {
                // (The live preview or a video has the render Dolphin: once it is done. The page
                // asks for each only once.)
                tokio::time::sleep(BUSY_POLL).await;
                continue;
            }
            let batch: Vec<String> = {
                let mut q = self.queue.lock().unwrap();
                let n = q.len().min(BATCH);
                q.drain(..n).collect()
            };
            let started = Instant::now();
            let mut told = Told::default();
            let result = self.render(&batch, &mut told, started).await;
            LOG.info(format!("{} of {} thumbnails in {} ms", told.made, batch.len(), started.elapsed().as_millis()));
            if let Err(err) = &result {
                LOG.warn(format!("Thumbnails: {err}"));
            }
            let left: Vec<String> = batch.into_iter().filter(|s| !told.shas.contains(s)).collect();
            let (again, left): (Vec<String>, Vec<String>) = match &result {
                Ok(Done::All) => left.into_iter().partition(|s| self.again.lock().unwrap().contains(s)),
                _ => (Vec::new(), left),
            };
            self.queue.lock().unwrap().extend(again);
            if matches!(result, Ok(Done::Stopped)) || (result.is_err() && (self.deps.busy)()) {
                // (Another took the render Dolphin, or it closed at one of them: the rest again.)
                let mut q = self.queue.lock().unwrap();
                for sha in left.into_iter().rev().filter(|s| !q.contains(s)).collect::<Vec<_>>() {
                    q.push_front(sha);
                }
            } else {
                for sha in left {
                    self.tell(&mut told, sha, None);
                }
            }
        }
    }

    /// A skin's thumbnail, made or not to be made, goes to the page.
    fn tell(&self, told: &mut Told, sha: String, png: Option<Vec<u8>>) {
        told.made += usize::from(png.is_some());
        told.shas.insert(sha.clone());
        self.again.lock().unwrap().remove(&sha);
        (self.deps.on_ready)(sha, png);
    }

    /// Whether a skin whose picture did not come is tried once more, in another Dolphin.
    fn try_again(&self, sha: &str) -> bool {
        self.again.lock().unwrap().insert(sha.to_owned())
    }

    /// The game made no picture of a skin: not tried again until the launcher starts again. (A
    /// batch that never started, with no card yet say, is tried again when the page asks again.)
    fn fail(&self, told: &mut Told, sha: &str) {
        self.failed.lock().unwrap().insert(sha.to_owned());
        self.tell(told, sha.to_owned(), None);
    }

    /// Makes the thumbnails of `batch` in one Dolphin, each told as it is made.
    async fn render(&self, batch: &[String], told: &mut Told, started: Instant) -> Result<Done, String> {
        let card = (self.deps.card)();
        let user_data = self.deps.user_data.clone();
        let thumbs = self.cache.dir().to_path_buf();
        let wanted = batch.to_vec();
        let (shots, files) = blocking(move || {
            let library = Library::open(&user_data);
            let skins: Vec<_> =
                wanted.iter().filter_map(|s| library.get(s)).filter(|s| s.build == PPLUS && s.checks.usable()).cloned().collect();
            if skins.is_empty() {
                return Ok((Vec::new(), Vec::new()));
            }
            let vol = Fat32Volume::open(Path::new(&card)).map_err(|e| format!("Could not read the SD card: {e}"))?;
            let mut fighters = BTreeMap::new();
            for s in &skins {
                if let std::collections::btree_map::Entry::Vacant(e) = fighters.entry(s.kind) {
                    if let Ok(f) = read_fighter(&vol, PPLUS_ROOT, s.kind) {
                        e.insert(f);
                    }
                }
            }
            let (requests, costumes): (Vec<SlotRequest>, Vec<Vec<u8>>) = skins
                .iter()
                .filter_map(|s| {
                    let pac = std::fs::read(library.pac_path(&s.sha256)).ok()?;
                    Some((SlotRequest { sha256: s.sha256.clone(), kind: s.kind, base_slot: s.base_slot }, pac))
                })
                .unzip();
            let mut data = Vec::new();
            let mut shots = Vec::new();
            for ((sha, placed), pac) in place(&fighters, &requests).into_iter().zip(costumes) {
                let Ok(p) = placed else { continue };
                shots.push(Shot { sha256: sha, kind: p.kind, slot: p.slot, file_no: p.file_no });
                data.push(SkinData { placement: p, pac, csp: None, stc: None, bp: None });
            }
            let mut files = overlay_files(&vol, PPLUS_ROOT, &fighters, &data, None)?;
            files.extend(stage_files(&vol, &thumbs.join("stage"))?);
            Ok((shots, files))
        })
        .await?;
        let Some(first) = shots.first().cloned() else { return Ok(Done::All) };
        LOG.info(format!("The card's files for {} pictures in {} ms", shots.len(), started.elapsed().as_millis()));

        let thumbs = self.cache.dir().to_path_buf();
        ppo_common::fs_stat::create_dir_all_async(&thumbs).await.map_err(|e| e.to_string())?;
        let key = sha256_hex(shots.iter().map(|s| s.sha256.as_str()).collect::<Vec<_>>().join(",").as_bytes())[..24].to_owned();
        let out = thumbs.join("render.overlay");
        let files = Arc::new(files);
        let overlay = CardOverlay {
            key,
            write: Arc::new(move |card: String| {
                let (out, files) = (out.clone(), files.clone());
                async move {
                    blocking(move || {
                        write_card_overlay(Path::new(&card), &files, &out)?;
                        Ok(out.to_string_lossy().into_owned())
                    })
                    .await
                }
                .boxed()
            }),
        };
        // The match starts with another fighter (its first seconds show "P1" over it), so every
        // skin is a swap: Mario, or Fox for a Mario skin.
        let warm_up = if first.kind == WARM_UP[0] { WARM_UP[1] } else { WARM_UP[0] };
        let replay = build_preview_replay(PreviewSetup { kind: warm_up as u8, costume: 0, stage: PREVIEW_STAGES[0] });
        let replay_file = thumbs.join("thumbs.brep");
        tokio::fs::write(&replay_file, &replay).await.map_err(|e| e.to_string())?;

        let (width, height) = VIEW;
        let dolphin = (self.deps.launch)(overlay, height);
        let command_id = format!("skins-thumbs-{}", self.runs.fetch_add(1, Ordering::SeqCst) + 1);
        let mut comm = Map::new();
        comm.insert("mode".into(), json!("normal"));
        comm.insert("replay".into(), json!(replay_file.to_string_lossy()));
        comm.insert("preview".into(), json!(true));
        comm.insert("previewLoop".into(), json!(PREVIEW_LOOP_FROM));
        comm.insert("previewView".into(), json!({ "width": width, "height": height, "fps": VIEW_FPS, "quality": VIEW_QUALITY }));
        comm.insert("previewKey".into(), json!(u32::from(KEY[0]) << 16 | u32::from(KEY[1]) << 8 | u32::from(KEY[2])));
        comm.insert("previewStill".into(), json!(true));
        comm.insert("previewFighter".into(), json!({ "port": 0, "kind": warm_up, "costume": 0 }));
        comm.insert("commandId".into(), json!(command_id));
        let result = self.shoot(&*dolphin, comm, &command_id, &shots, told).await;
        let _ = dolphin.close().await;
        result
    }

    async fn shoot(
        &self,
        dolphin: &dyn RenderDolphin,
        mut comm: Map<String, Value>,
        command_id: &str,
        shots: &[Shot],
        told: &mut Told,
    ) -> Result<Done, String> {
        let taken = || (self.deps.busy)();
        dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
        let deadline = Instant::now() + START_TIMEOUT;
        let port = loop {
            if taken() {
                return Ok(Done::Stopped);
            }
            if !dolphin.is_open() {
                return Err("Dolphin closed while starting".into());
            }
            let status = dolphin.read_status().await.map_err(|e| e.to_string())?;
            if let Some(status) = status.filter(|s| s.command_id.as_deref() == Some(command_id)) {
                if status.state == Some(ReplayPlaybackState::Error) {
                    return Err(status.error.unwrap_or_default());
                }
                let port = status.raw_field("viewPort").as_ref().and_then(Value::as_u64);
                if let (Some(port), Some(ReplayPlaybackState::Playing)) = (port, status.state) {
                    break port;
                }
            }
            if Instant::now() > deadline {
                return Err("the match did not start".into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let mut frames = Frames::open(port).await?;
        for (i, shot) in shots.iter().enumerate() {
            if taken() {
                return Ok(Done::Stopped);
            }
            if !dolphin.is_open() {
                // (Closed at the last one, which is told: the rest in another. At once: not again.)
                return if i > 0 { Ok(Done::Stopped) } else { Err("Dolphin closed".into()) };
            }
            let deadline = Instant::now() + PICK_TIMEOUT;
            comm.insert("previewFighter".into(), json!({ "port": 0, "kind": shot.kind, "costume": shot.file_no }));
            dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
            let frame = frames.after_hold(deadline).await;
            let Some(frame) = frame else {
                if taken() {
                    return Ok(Done::Stopped);
                }
                LOG.warn(format!("No picture of {} (fighter {}, slot {})", &shot.sha256[..12], shot.kind, shot.slot));
                // (One that never came or closed the game is the skin's fault; not that the stream ended.)
                if !(frames.ended && dolphin.is_open() && self.try_again(&shot.sha256)) {
                    self.fail(told, &shot.sha256);
                }
                if frames.ended {
                    return Ok(Done::Stopped);
                }
                continue;
            };
            let png = blocking(move || {
                let picture = decode_jpeg(&frame)?;
                let thumb = key_frame(&picture).ok_or("no fighter in the picture")?;
                encode_png(&thumb)
            })
            .await;
            match png {
                Ok(png) => {
                    let _ = self.cache.put(&shot.sha256, &png);
                    self.tell(told, shot.sha256.clone(), Some(png));
                }
                Err(err) => {
                    LOG.warn(format!("Thumbnail of {}: {err}", &shot.sha256[..12]));
                    self.fail(told, &shot.sha256);
                }
            }
        }
        Ok(Done::All)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;
    use ppo_dolphin_base::error::DolphinResult;
    use ppo_dolphin_base::types::ReplayPlaybackStatus;

    /// A green fighter on the key, as the live view sends it.
    fn frame() -> Vec<u8> {
        let (w, h) = (320usize, 240usize);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| if (130..190).contains(&(i % w)) && (60..180).contains(&(i / w)) { [20, 200, 40] } else { KEY })
            .collect();
        let mut jpeg = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
        jpeg.set_size(w, h);
        let mut jpeg = jpeg.start_compress(Vec::new()).unwrap();
        jpeg.write_scanlines(&rgb).unwrap();
        let jpeg = jpeg.finish().unwrap();
        [format!("Content-Length: {}\r\n\r\n", jpeg.len()).as_bytes(), &jpeg, b"\r\n"].concat()
    }

    /// A render Dolphin that sends a frame a swap's hold after each pick.
    struct Fake {
        port: u16,
        picks: tokio::sync::mpsc::UnboundedSender<()>,
    }

    impl RenderDolphin for Fake {
        fn play(&self, _: Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
            let _ = self.picks.send(());
            async { Ok(()) }.boxed()
        }
        fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
            let raw = json!({ "commandId": "t", "state": "playing", "viewPort": self.port });
            async move { Ok(Some(ReplayPlaybackStatus::from_raw(raw))) }.boxed()
        }
        fn is_open(&self) -> bool {
            true
        }
        fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
            async { Ok(()) }.boxed()
        }
    }

    #[tokio::test]
    async fn each_is_told_as_it_is_made_and_the_rest_is_left_when_another_takes_the_dolphin() {
        let tmp = std::env::temp_dir().join(format!("skin-thumbs-{}", std::process::id()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (picks, mut picked) = tokio::sync::mpsc::unbounded_channel();
        let dolphin = Fake { port: listener.local_addr().unwrap().port(), picks };
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            // (The first request starts the match.)
            picked.recv().await;
            while picked.recv().await.is_some() {
                tokio::time::sleep(HOLD + Duration::from_millis(50)).await;
                stream.write_all(&frame()).await.unwrap();
            }
        });
        let busy = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(Mutex::new(Vec::new()));
        let (b, b2, r) = (busy.clone(), busy.clone(), ready.clone());
        let service = ThumbnailService::new(ThumbDeps {
            user_data: tmp.clone(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(move || b.load(Ordering::SeqCst)),
            // The preview opens once the second is made.
            on_ready: Arc::new(move |sha, png| {
                let mut r = r.lock().unwrap();
                r.push((sha, png.is_some()));
                b2.store(r.len() == 2, Ordering::SeqCst);
            }),
        });
        let shots: Vec<Shot> = (0..3u32).map(|n| Shot { sha256: format!("{n}").repeat(64), kind: 0, slot: n, file_no: n }).collect();
        let mut told = Told::default();
        let done = service.shoot(&dolphin, Map::new(), "t", &shots, &mut told).await.unwrap();
        assert!(matches!(done, Done::Stopped));
        assert_eq!(*ready.lock().unwrap(), [(shots[0].sha256.clone(), true), (shots[1].sha256.clone(), true)]);
        assert!(service.cached(&shots[1].sha256).is_some());
        assert!(!told.shas.contains(&shots[2].sha256));
        assert!(!service.failed.lock().unwrap().contains(&shots[2].sha256));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn a_lost_picture_leaves_the_rest_for_another_dolphin_and_a_skin_is_tried_twice() {
        let tmp = std::env::temp_dir().join(format!("skin-thumbs-lost-{}", std::process::id()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (picks, mut picked) = tokio::sync::mpsc::unbounded_channel();
        let dolphin = Fake { port: listener.local_addr().unwrap().port(), picks };
        tokio::spawn(async move {
            // Each Dolphin shows one pick and hangs up at the next.
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                picked.recv().await;
                picked.recv().await;
                tokio::time::sleep(HOLD + Duration::from_millis(50)).await;
                stream.write_all(&frame()).await.unwrap();
                picked.recv().await;
            }
        });
        let ready = Arc::new(Mutex::new(Vec::new()));
        let r = ready.clone();
        let service = ThumbnailService::new(ThumbDeps {
            user_data: tmp.clone(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(|| false),
            on_ready: Arc::new(move |sha, png| r.lock().unwrap().push((sha, png.is_some()))),
        });
        let [a, b, c] = ["a", "b", "c"].map(|s| s.repeat(64));
        let shot = |sha: &String| Shot { sha256: sha.clone(), kind: 0, slot: 0, file_no: 0 };
        // (b is lost each time: told only once it was tried twice.)
        for shots in [[&a, &b], [&c, &b]] {
            let shots = shots.map(shot);
            let done = service.shoot(&dolphin, Map::new(), "t", &shots, &mut Told::default()).await.unwrap();
            assert!(matches!(done, Done::Stopped));
        }
        assert_eq!(*ready.lock().unwrap(), [(a, true), (c, true), (b, false)]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
