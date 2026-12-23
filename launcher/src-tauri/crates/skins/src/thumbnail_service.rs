//! Library skins' thumbnails made by the game (docs/design/skins-library.md §5): the render Dolphin
//! plays the preview match (preview_replay.rs) on a stage that draws nothing, with the skins in
//! extra slots of the card overlay, the background cleared to a key colour and the fighter
//! standing still; each skin is picked in turn and the first picture after its swap is keyed into
//! a PNG (thumbnails.rs). Thumbnails asked for last are made first (the page asks for the tiles
//! it shows), a batch to one Dolphin start.
//!
//! The photographs a skin's missing pictures are made of (portraits.rs) are taken the same way, larger:
//! the fighter turned towards the camera, then only its head (posed_model.rs).

use crate::card_overlay::{write_card_overlay, CardFile};
use crate::extra_slots::{overlay_files, place, read_fighter, SkinData, SlotRequest, PPLUS_ROOT};
use crate::import::encode_png;
use crate::extra_slots::Image;
use crate::library::{on_some_cores, sha256_hex, ImportResult, Library, PPLUS};
use crate::pack::packed_costume;
use crate::posed_model::pose;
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
/// The picture asked for, a thumbnail's (the fighter about 290 px tall) and a photograph's.
const THUMB_VIEW: (u32, u32) = (1280, 720);
const PHOTO_VIEW: (u32, u32) = (1920, 1080);
/// Frames a second of it: well over one to a [`HOLD`], and no more of a photograph's than can be read.
const THUMB_FPS: u32 = 60;
const PHOTO_FPS: u32 = 20;
/// Skins photographed to one Dolphin start.
const PHOTO_BATCH: usize = 8;
/// Frames of each photograph, and how many of the view's from one to the next. A blink is in two of them at most
/// (portraits.rs picks), and the last is taken before the game puts "P1" over the fighter: 0.55 s after a swap,
/// for two seconds.
const PHOTO_FRAMES: usize = 5;
const PHOTO_APART: usize = 2;
/// Less of the model than this being the head's is no head (Game & Watch, a model with other bones).
const LEAST_HEAD: f32 = 0.02;
/// Without chroma subsampling (LiveView: above 90), so the key's edge stays sharp.
const VIEW_QUALITY: u32 = 95;

/// How often to look whether the render Dolphin is free again.
const BUSY_POLL: Duration = Duration::from_millis(500);

/// What the match starts with: Mario, or Fox when the first skin is Mario's (gmCharacterKind).
const WARM_UP: [u32; 2] = [0x00, 0x07];

/// The render Dolphin for thumbnails, reading the card through `overlay`, drawing at least so many lines.
pub type LaunchThumbs = Arc<dyn Fn(CardOverlay, u32) -> Arc<dyn RenderDolphin> + Send + Sync>;

/// A skin photographed for its pictures, on the key colour ([`KEY`]): a few frames of each, taken at the same
/// times after it appeared.
pub struct Photos {
    pub body: Vec<Image>,
    /// Only its head. Empty: the model has none to be told apart.
    pub head: Vec<Image>,
}

pub struct ThumbDeps {
    /// `<userData>`.
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    pub launch: LaunchThumbs,
    /// The render Dolphin is another's now (a video being made, the live preview): wait.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A game is open: what the launcher photographs by itself waits.
    pub playing: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A thumbnail made (its PNG) or that could not be (`None`).
    pub on_ready: Arc<dyn Fn(String, Option<Vec<u8>>) + Send + Sync>,
    /// A skin photographed ([`ThumbnailService::photograph`]), or that could not be.
    pub on_photos: Arc<dyn Fn(String, Option<Photos>) + Send + Sync>,
}

pub struct ThumbnailService {
    deps: ThumbDeps,
    cache: ThumbCache,
    queue: Mutex<VecDeque<String>>,
    /// Skins to photograph: before the thumbnails, the player waits for them.
    photos: Mutex<VecDeque<String>>,
    /// Ones the player no longer wants photographed ([`Self::dont_photograph`]), which a batch may still have.
    unwanted: Mutex<std::collections::HashSet<String>>,
    /// Ones the launcher photographs by itself ([`Self::held`]), until they are.
    by_itself: Mutex<std::collections::HashSet<String>>,
    /// Ones of the batch being photographed that are still to come: asked for again, they are on their way.
    under_way: Mutex<std::collections::HashSet<String>>,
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

/// What is taken of a skin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Thumb,
    Body,
    Head,
}

/// One picture of a batch, its costume placed on the card.
#[derive(Debug, Clone)]
struct Shot {
    sha256: String,
    view: View,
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
    /// Cancelled before their turn: nobody is told.
    skipped: BTreeSet<String>,
}

/// The live view's frames as they come. Read on a task of their own: Dolphin hangs up on a viewer that takes
/// nothing for a second (LiveView.cpp), and a skin's photographs take a while to decode.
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

    /// The next frames, [`PHOTO_APART`] apart; as many as come by `deadline`.
    async fn some(&mut self, first: Vec<u8>, deadline: Instant) -> Vec<Vec<u8>> {
        let mut out = vec![first];
        for n in 1..=(PHOTO_FRAMES - 1) * PHOTO_APART {
            let Some((_, frame)) = self.next(deadline).await else { break };
            if n % PHOTO_APART == 0 {
                out.push(frame);
            }
        }
        out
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
            photos: Mutex::new(VecDeque::new()),
            unwanted: Mutex::new(Default::default()),
            by_itself: Mutex::new(Default::default()),
            under_way: Mutex::new(Default::default()),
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

    /// Photographs these skins, each coming through `on_photos`. `by_itself`: the player didn't ask for them now,
    /// so they wait while a game is open.
    pub fn photograph(self: &Arc<Self>, shas: &[String], by_itself: bool) {
        self.ask(shas, by_itself);
        self.start();
    }

    fn ask(&self, shas: &[String], by_itself: bool) {
        let mut q = self.photos.lock().unwrap();
        let mut unwanted = self.unwanted.lock().unwrap();
        let mut alone = self.by_itself.lock().unwrap();
        let under_way = self.under_way.lock().unwrap();
        for sha in shas {
            unwanted.remove(sha);
            let asked = q.contains(sha) || under_way.contains(sha);
            if !asked {
                q.push_back(sha.clone());
            }
            if !by_itself {
                alone.remove(sha);
            } else if !asked {
                alone.insert(sha.clone());
            }
        }
    }

    /// Whether a skin waits for the open game to close.
    fn held(&self, sha: &str) -> bool {
        self.by_itself.lock().unwrap().contains(sha) && (self.deps.playing)()
    }

    /// The next skins to photograph, none of them held.
    fn next_photos(&self) -> Vec<String> {
        let mut q = self.photos.lock().unwrap();
        let batch: Vec<String> = q.iter().filter(|s| !self.held(s)).take(PHOTO_BATCH).cloned().collect();
        q.retain(|s| !batch.contains(s));
        *self.under_way.lock().unwrap() = batch.iter().cloned().collect();
        batch
    }

    /// The player cancelled these: the ones not photographed yet are not, and `on_photos` isn't told of them. The
    /// Dolphin closes when it has no others.
    pub fn dont_photograph(&self, shas: &[String]) {
        let mut q = self.photos.lock().unwrap();
        q.retain(|s| !shas.contains(s));
        self.unwanted.lock().unwrap().extend(shas.iter().cloned());
        self.by_itself.lock().unwrap().retain(|s| !shas.contains(s));
        self.under_way.lock().unwrap().retain(|s| !shas.contains(s));
    }

    /// Whether a shot is of a skin cancelled since its batch began.
    fn is_unwanted(&self, shot: &Shot) -> bool {
        shot.view != View::Thumb && self.unwanted.lock().unwrap().contains(&shot.sha256)
    }

    /// Nothing is left to make.
    fn idle(&self) -> bool {
        self.queue.lock().unwrap().is_empty() && self.photos.lock().unwrap().is_empty()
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
            let batch = self.next_photos();
            let photos = !batch.is_empty();
            let batch = if photos {
                batch
            } else {
                let mut q = self.queue.lock().unwrap();
                let n = q.len().min(BATCH);
                q.drain(..n).collect()
            };
            if batch.is_empty() {
                // (All that is left waits for the open game to close.)
                tokio::time::sleep(BUSY_POLL).await;
                continue;
            }
            let queue = if photos { &self.photos } else { &self.queue };
            let started = Instant::now();
            let mut told = Told::default();
            let result = self.render(&batch, photos, &mut told, started).await;
            let what = if photos { "skins photographed" } else { "thumbnails" };
            LOG.info(format!("{} of {} {what} in {} ms", told.made, batch.len(), started.elapsed().as_millis()));
            if let Err(err) = &result {
                LOG.warn(format!("Thumbnails: {err}"));
            }
            let taken = (self.deps.busy)() || (photos && batch.iter().any(|s| self.held(s)));
            let mut left: Vec<String> = batch.into_iter().filter(|s| !told.shas.contains(s)).collect();
            if photos {
                // (The cancelled ones; one asked for again since is in the queue again.)
                let mut unwanted = self.unwanted.lock().unwrap();
                left.retain(|s| !unwanted.contains(s) && !told.skipped.contains(s));
                unwanted.clear();
            }
            let (again, left): (Vec<String>, Vec<String>) = match &result {
                Ok(Done::All) => left.into_iter().partition(|s| self.again.lock().unwrap().contains(s)),
                // (Dolphin closed before the match showed, say. The player asked for these.)
                Err(_) if photos && !taken => left.into_iter().partition(|s| self.try_again(s)),
                _ => (Vec::new(), left),
            };
            queue.lock().unwrap().extend(again);
            if matches!(result, Ok(Done::Stopped)) || (result.is_err() && taken) {
                // (Another took the render Dolphin, or it closed at one of them: the rest again.)
                let mut q = queue.lock().unwrap();
                for sha in left.into_iter().rev().filter(|s| !q.contains(s)).collect::<Vec<_>>() {
                    q.push_front(sha);
                }
            } else {
                for sha in left {
                    if photos {
                        self.tell_photos(&mut told, sha, None);
                    } else {
                        self.tell(&mut told, sha, None);
                    }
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

    fn tell_photos(&self, told: &mut Told, sha: String, photos: Option<Photos>) {
        told.made += usize::from(photos.is_some());
        told.shas.insert(sha.clone());
        self.again.lock().unwrap().remove(&sha);
        self.by_itself.lock().unwrap().remove(&sha);
        self.under_way.lock().unwrap().remove(&sha);
        (self.deps.on_photos)(sha, photos);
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

    /// Makes the thumbnails (or `photos`: the photographs) of `batch` in one Dolphin, each told as it is made.
    async fn render(&self, batch: &[String], photos: bool, told: &mut Told, started: Instant) -> Result<Done, String> {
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
            let views: &[View] = if photos { &[View::Body, View::Head] } else { &[View::Thumb] };
            let costumes = on_some_cores(&skins, |_, s| {
                let Ok(pac) = std::fs::read(library.pac_path(&s.sha256)) else { return Vec::new() };
                views.iter().filter_map(|&view| Some((view, costume_for(view, s.kind, &pac)?))).collect::<Vec<_>>()
            });
            let (requests, costumes): (Vec<SlotRequest>, Vec<(View, Vec<u8>)>) = skins
                .iter()
                .zip(costumes)
                .flat_map(|(s, views)| views.into_iter().map(|v| (SlotRequest { sha256: s.sha256.clone(), kind: s.kind, base_slot: s.base_slot }, v)))
                .unzip();
            let mut data = Vec::new();
            let mut shots = Vec::new();
            for ((sha, placed), (view, pac)) in place(&fighters, &requests).into_iter().zip(costumes) {
                let Ok(p) = placed else { continue };
                shots.push(Shot { sha256: sha, view, kind: p.kind, slot: p.slot, file_no: p.file_no });
                data.push(SkinData { placement: p, pac, csp: None, stc: None, bp: None });
            }
            let mut files = overlay_files(&vol, PPLUS_ROOT, &fighters, &data)?;
            files.extend(stage_files(&vol, &thumbs.join("stage"))?);
            Ok((shots, files))
        })
        .await?;
        let Some(first) = shots.first().cloned() else { return Ok(Done::All) };
        LOG.info(format!("The card's files for {} pictures in {} ms", shots.len(), started.elapsed().as_millis()));

        let thumbs = self.cache.dir().to_path_buf();
        ppo_common::fs_stat::create_dir_all_async(&thumbs).await.map_err(|e| e.to_string())?;
        let key = sha256_hex(shots.iter().map(|s| format!("{}{:?}", s.sha256, s.view)).collect::<Vec<_>>().join(",").as_bytes())[..24].to_owned();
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

        let (width, height) = if photos { PHOTO_VIEW } else { THUMB_VIEW };
        let dolphin = (self.deps.launch)(overlay, height);
        let command_id = format!("skins-thumbs-{}", self.runs.fetch_add(1, Ordering::SeqCst) + 1);
        let mut comm = Map::new();
        comm.insert("mode".into(), json!("normal"));
        comm.insert("replay".into(), json!(replay_file.to_string_lossy()));
        comm.insert("preview".into(), json!(true));
        comm.insert("previewLoop".into(), json!(PREVIEW_LOOP_FROM));
        comm.insert("previewView".into(), json!({ "width": width, "height": height, "fps": if photos { PHOTO_FPS } else { THUMB_FPS }, "quality": VIEW_QUALITY }));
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
        // (Another has the render Dolphin, or a game was opened, which it would slow down.)
        let taken = || (self.deps.busy)() || shots.iter().any(|s| s.view != View::Thumb && self.held(&s.sha256));
        dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
        let deadline = Instant::now() + START_TIMEOUT;
        let port = loop {
            if taken() {
                return Ok(Done::Stopped);
            }
            if shots.iter().all(|s| self.is_unwanted(s)) {
                told.skipped.extend(shots.iter().map(|s| s.sha256.clone()));
                return Ok(Done::All);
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
        let mut body: Vec<Vec<u8>> = Vec::new();
        let mut later: Option<&str> = None;
        for (i, shot) in shots.iter().enumerate() {
            if later == Some(shot.sha256.as_str()) {
                continue;
            }
            if told.skipped.contains(&shot.sha256) || self.is_unwanted(shot) {
                body.clear();
                told.skipped.insert(shot.sha256.clone());
                continue;
            }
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
                LOG.warn(format!("No picture of {} (fighter {}, slot {}, {:?})", &shot.sha256[..12], shot.kind, shot.slot, shot.view));
                // (A thumbnail that never came or closed the game is the skin's fault.)
                let lost = frames.ended && dolphin.is_open();
                if (lost || shot.view != View::Thumb) && self.try_again(&shot.sha256) {
                    if frames.ended {
                        return Ok(Done::Stopped);
                    }
                    body.clear();
                    later = Some(&shot.sha256);
                    continue;
                }
                match shot.view {
                    View::Thumb => self.fail(told, &shot.sha256),
                    View::Body => self.tell_photos(told, shot.sha256.clone(), None),
                    View::Head => self.developed(told, shot, std::mem::take(&mut body), Vec::new()).await,
                }
                if frames.ended {
                    return Ok(Done::Stopped);
                }
                continue;
            };
            if shot.view != View::Thumb {
                // (Without a body its head is of no use: told already.)
                let mut head = frames.some(frame, deadline).await;
                if shot.view == View::Body {
                    body = std::mem::take(&mut head);
                }
                let last = shots.get(i + 1).is_none_or(|next| next.sha256 != shot.sha256);
                if last && !told.shas.contains(&shot.sha256) {
                    self.developed(told, shot, std::mem::take(&mut body), head).await;
                }
                continue;
            }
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

    /// A skin's photographs, decoded, told.
    async fn developed(&self, told: &mut Told, shot: &Shot, body: Vec<Vec<u8>>, head: Vec<Vec<u8>>) {
        let photos = blocking(move || {
            let decoded = |frames: Vec<Vec<u8>>| frames.iter().map(|f| decode_jpeg(f)).collect::<Result<Vec<_>, _>>();
            if body.is_empty() {
                return Err("no picture".into());
            }
            Ok(Photos { body: decoded(body)?, head: decoded(head)? })
        })
        .await;
        if let Err(err) = &photos {
            LOG.warn(format!("Photographs of {}: {err}", &shot.sha256[..12]));
        }
        self.tell_photos(told, shot.sha256.clone(), photos.ok());
    }
}

/// How far a fighter is turned towards the camera for a photograph, in degrees: the game's sees it from the side,
/// and Marth and Roy (gmCharacterKind) stand with their backs to it.
fn photo_turn(kind: u32) -> f32 {
    match kind {
        0x13 | 0x32 => -115.0,
        0x02 | 0x28 => -65.0,
        _ => -40.0,
    }
}

/// The costume file the game draws for `view`. `None`: there is nothing to draw.
fn costume_for(view: View, kind: u32, pac: &[u8]) -> Option<Vec<u8>> {
    match view {
        View::Thumb => Some(pac.to_vec()),
        // (A model that can't be read is photographed as it is.)
        View::Body => Some(pose(pac, photo_turn(kind), false).map_or_else(|_| pac.to_vec(), |p| packed_costume(&p.arc))),
        View::Head => pose(pac, photo_turn(kind), true).ok().filter(|p| p.head >= LEAST_HEAD).map(|p| packed_costume(&p.arc)),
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
            playing: Arc::new(|| false),
            // The preview opens once the second is made.
            on_ready: Arc::new(move |sha, png| {
                let mut r = r.lock().unwrap();
                r.push((sha, png.is_some()));
                b2.store(r.len() == 2, Ordering::SeqCst);
            }),
            on_photos: Arc::new(|_, _| unreachable!()),
        });
        let shots: Vec<Shot> = (0..3u32).map(|n| Shot { sha256: format!("{n}").repeat(64), view: View::Thumb, kind: 0, slot: n, file_no: n }).collect();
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
                for _ in 0..=(PHOTO_FRAMES - 1) * PHOTO_APART {
                    stream.write_all(&frame()).await.unwrap();
                }
                picked.recv().await;
            }
        });
        let taken = Arc::new(Mutex::new(Vec::new()));
        let t = taken.clone();
        let service = ThumbnailService::new(ThumbDeps {
            user_data: std::env::temp_dir(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(|| false),
            playing: Arc::new(|| false),
            on_ready: Arc::new(|_, _| unreachable!()),
            on_photos: Arc::new(move |sha, photos| t.lock().unwrap().push((sha, photos.map(|p| (p.body.len(), p.head.len()))))),
        });
        let shot = |sha: &str, view| Shot { sha256: sha.repeat(64), view, kind: 0, slot: 0, file_no: 0 };
        let shots = [shot("a", View::Body), shot("a", View::Head), shot("b", View::Body)];
        for (from, told_of) in [(0, 0), (0, 1), (2, 1)] {
            let mut told = Told::default();
            let done = service.shoot(&dolphin, Map::new(), "t", &shots[from..], &mut told).await.unwrap();
            assert_eq!(matches!(done, Done::Stopped), from == 0);
            assert_eq!(told.shas.len(), told_of);
        }
        // (Its head never came: made of its body alone.)
        assert_eq!(*taken.lock().unwrap(), [("a".repeat(64), Some((PHOTO_FRAMES, 0))), ("b".repeat(64), Some((PHOTO_FRAMES, 0)))]);
    }

    #[tokio::test]
    async fn a_skin_is_told_with_the_frames_of_its_body_and_its_head() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (picks, mut picked) = tokio::sync::mpsc::unbounded_channel();
        let dolphin = Fake { port: listener.local_addr().unwrap().port(), picks };
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            picked.recv().await;
            while picked.recv().await.is_some() {
                tokio::time::sleep(HOLD + Duration::from_millis(50)).await;
                for _ in 0..=(PHOTO_FRAMES - 1) * PHOTO_APART {
                    stream.write_all(&frame()).await.unwrap();
                }
            }
        });
        let taken = Arc::new(Mutex::new(Vec::new()));
        let t = taken.clone();
        let service = ThumbnailService::new(ThumbDeps {
            user_data: std::env::temp_dir(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(|| false),
            playing: Arc::new(|| false),
            on_ready: Arc::new(|_, _| unreachable!()),
            on_photos: Arc::new(move |sha, photos| t.lock().unwrap().push((sha, photos.map(|p| (p.body.len(), p.head.len()))))),
        });
        // (The second is all head: it has a body only.)
        let shot = |sha: &str, view| Shot { sha256: sha.repeat(64), view, kind: 0, slot: 0, file_no: 0 };
        let shots = [shot("a", View::Body), shot("a", View::Head), shot("b", View::Body)];
        let mut told = Told::default();
        service.shoot(&dolphin, Map::new(), "t", &shots, &mut told).await.unwrap();
        let all = PHOTO_FRAMES;
        assert_eq!(*taken.lock().unwrap(), [("a".repeat(64), Some((all, all))), ("b".repeat(64), Some((all, 0)))]);
        assert_eq!(told.made, 2);
    }

    #[tokio::test]
    async fn a_cancelled_skin_is_not_photographed_and_the_others_are() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (picks, mut picked) = tokio::sync::mpsc::unbounded_channel();
        let dolphin = Fake { port: listener.local_addr().unwrap().port(), picks };
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            picked.recv().await;
            while picked.recv().await.is_some() {
                tokio::time::sleep(HOLD + Duration::from_millis(50)).await;
                for _ in 0..=(PHOTO_FRAMES - 1) * PHOTO_APART {
                    stream.write_all(&frame()).await.unwrap();
                }
            }
        });
        let taken = Arc::new(Mutex::new(Vec::new()));
        let t = taken.clone();
        let service = ThumbnailService::new(ThumbDeps {
            user_data: std::env::temp_dir(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(|| false),
            playing: Arc::new(|| false),
            on_ready: Arc::new(|_, _| unreachable!()),
            on_photos: Arc::new(move |sha, _| t.lock().unwrap().push(sha)),
        });
        let shot = |sha: &str| Shot { sha256: sha.repeat(64), view: View::Body, kind: 0, slot: 0, file_no: 0 };
        let shots = [shot("a"), shot("b"), shot("c")];
        service.dont_photograph(&["b".repeat(64)]);
        let mut told = Told::default();
        service.shoot(&dolphin, Map::new(), "t", &shots, &mut told).await.unwrap();
        assert_eq!(*taken.lock().unwrap(), ["a".repeat(64), "c".repeat(64)]);
        assert!(told.skipped.contains(&shots[1].sha256));

        // All of them: done before the match shows (this one's never does).
        service.dont_photograph(&["a".repeat(64), "c".repeat(64)]);
        let done = service.shoot(&dolphin, Map::new(), "another", &shots, &mut Told::default()).await.unwrap();
        assert!(matches!(done, Done::All));
        assert_eq!(taken.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn what_is_photographed_by_itself_waits_while_a_game_is_open() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (picks, mut picked) = tokio::sync::mpsc::unbounded_channel();
        let dolphin = Fake { port: listener.local_addr().unwrap().port(), picks };
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            picked.recv().await;
            while picked.recv().await.is_some() {
                tokio::time::sleep(HOLD + Duration::from_millis(50)).await;
                for _ in 0..=(PHOTO_FRAMES - 1) * PHOTO_APART {
                    stream.write_all(&frame()).await.unwrap();
                }
            }
        });
        let playing = Arc::new(AtomicBool::new(true));
        let taken = Arc::new(Mutex::new(Vec::new()));
        let (p, p2, t) = (playing.clone(), playing.clone(), taken.clone());
        let service = ThumbnailService::new(ThumbDeps {
            user_data: std::env::temp_dir(),
            card: Arc::new(String::new),
            launch: Arc::new(|_, _| unreachable!()),
            busy: Arc::new(|| false),
            playing: Arc::new(move || p.load(Ordering::SeqCst)),
            on_ready: Arc::new(|_, _| unreachable!()),
            // A game is opened once the first is made.
            on_photos: Arc::new(move |sha, _| {
                t.lock().unwrap().push(sha);
                p2.store(true, Ordering::SeqCst);
            }),
        });
        let [a, b, c] = ["a", "b", "c"].map(|s| s.repeat(64));

        // While a game is open, only what the player asks for; that includes one that waited.
        service.ask(&[a.clone(), b.clone()], true);
        assert!(service.next_photos().is_empty());
        service.ask(&[c.clone()], false);
        assert_eq!(service.next_photos(), [c.clone()]);
        service.ask(&[b.clone()], false);
        assert_eq!(service.next_photos(), [b.clone()]);

        // With none open the rest, and one on its way is not photographed twice.
        playing.store(false, Ordering::SeqCst);
        service.ask(&[c.clone()], true);
        assert_eq!(service.next_photos(), [a.clone(), c.clone()]);
        service.ask(&[a.clone(), c.clone()], true);
        assert!(service.idle());

        let shots = [&a, &c].map(|s| Shot { sha256: s.clone(), view: View::Body, kind: 0, slot: 0, file_no: 0 });
        let done = service.shoot(&dolphin, Map::new(), "t", &shots, &mut Told::default()).await.unwrap();
        assert!(matches!(done, Done::Stopped));
        assert_eq!(*taken.lock().unwrap(), [a.clone()]);

        // The one made can be asked for again, and the other is still on its way.
        service.ask(&[a.clone(), c.clone()], false);
        assert_eq!(service.next_photos(), [a]);
    }
}
