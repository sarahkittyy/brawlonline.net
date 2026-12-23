//! Library skins' thumbnails made by the game (docs/design/skins-library.md §5): the render Dolphin
//! plays the preview match (preview_replay.rs) on a stage that draws nothing, with the skins in
//! extra slots of the card overlay, the background cleared to a key colour and the fighter
//! standing still; each skin is picked in turn and the first picture after its swap is keyed into
//! a PNG (thumbnails.rs). Thumbnails asked for last are made first (the page asks for the tiles
//! it shows), a batch to one Dolphin start.

use crate::card_overlay::{write_card_overlay, CardFile};
use crate::extra_slots::{overlay_files, place, read_fighter, SkinData, SlotRequest, PPLUS_ROOT};
use crate::import::encode_png;
use crate::library::{sha256_hex, Library, PPLUS};
use crate::preview_replay::{build_preview_replay, PreviewSetup, PREVIEW_LOOP_FROM, PREVIEW_STAGES};
use crate::thumbnails::{blank_stage, decode_jpeg, key_frame, take_part, ThumbCache, CACHE_BYTES, KEY, THUMB_STAGE_FILES};
use futures::FutureExt;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_base::types::ReplayPlaybackState;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LOG: Scope = Scope::new("skins/thumbs");

/// Skins to one Dolphin start (each about a second after the first's ~5 s).
const BATCH: usize = 24;
/// The match must be showing by then.
const START_TIMEOUT: Duration = Duration::from_secs(90);
/// A skin's picture must come by then after its pick.
const PICK_TIMEOUT: Duration = Duration::from_secs(8);
/// A pause in the picture this long is the swap's hold (core PreviewSwapStart): the next frame is
/// the new fighter, standing.
const HOLD: Duration = Duration::from_millis(250);
/// The picture asked for: the fighter about 290 px tall at the render Dolphin's 2x.
const VIEW_WIDTH: u32 = 1280;
const VIEW_HEIGHT: u32 = 720;
/// Without chroma subsampling (LiveView: above 90), so the key's edge stays sharp.
const VIEW_QUALITY: u32 = 95;

/// What the match starts with: Mario, or Fox when the first skin is Mario's (gmCharacterKind).
const WARM_UP: [u32; 2] = [0x00, 0x07];

/// The render Dolphin for thumbnails, reading the card through `overlay`.
pub type LaunchThumbs = Arc<dyn Fn(CardOverlay) -> Arc<dyn RenderDolphin> + Send + Sync>;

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
    running: AtomicBool,
    runs: AtomicU64,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The stage's files drawing nothing, made once per card file (packing them takes seconds):
/// `<thumbs>/stage/<sha256 of the card's file>.pac`.
fn stage_files(vol: &Fat32Volume, dir: &Path) -> Result<Vec<CardFile>, String> {
    let stages = format!("{PPLUS_ROOT}/pf/stage/melee");
    let entry = vol.lookup(&stages).map_err(|e| e.to_string())?.ok_or("no stages on the card")?;
    let mut out = Vec::new();
    for e in vol.list_dir(entry.first_cluster).map_err(|e| e.to_string())? {
        let name = e.name.to_uppercase();
        if !name.starts_with(THUMB_STAGE_FILES) || !name[THUMB_STAGE_FILES.len()..].starts_with("_0") {
            continue;
        }
        let path = format!("{stages}/{}", e.name);
        let data = vol.read_file(&path).map_err(|e| e.to_string())?;
        let kept = dir.join(format!("{}.pac", sha256_hex(&data)));
        let blank = match std::fs::read(&kept) {
            Ok(b) => b,
            Err(_) => {
                let (b, _) = blank_stage(&data)?;
                ppo_common::fs_stat::create_dir_all(dir).map_err(|e| e.to_string())?;
                std::fs::write(&kept, &b).map_err(|e| e.to_string())?;
                b
            }
        };
        out.push(CardFile { path, data: blank });
    }
    Ok(out)
}

/// One skin of a batch, placed on the card.
#[derive(Debug, Clone)]
struct Shot {
    sha256: String,
    kind: u32,
    slot: u32,
    file_no: u32,
}

/// The live view's frames as they come.
struct Frames {
    stream: tokio::net::TcpStream,
    buf: Vec<u8>,
}

impl Frames {
    async fn open(port: u64) -> Result<Frames, String> {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port as u16)).await.map_err(|e| e.to_string())?;
        stream.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.map_err(|e| e.to_string())?;
        Ok(Frames { stream, buf: Vec::new() })
    }

    /// The next frame and when it came, or none by `deadline`.
    async fn next(&mut self, deadline: Instant) -> Option<(Instant, Vec<u8>)> {
        loop {
            if let Some(part) = take_part(&mut self.buf) {
                return Some((Instant::now(), part));
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let mut chunk = vec![0u8; 1 << 16];
            match tokio::time::timeout(left, self.stream.read(&mut chunk)).await {
                Ok(Ok(n)) if n > 0 => self.buf.extend_from_slice(&chunk[..n]),
                _ => return None,
            }
        }
    }

    /// The first frame after the picture's hold (a swap), from now.
    async fn after_hold(&mut self, deadline: Instant) -> Option<Vec<u8>> {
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
        if !self.queue.lock().unwrap().is_empty() && !self.running.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            tokio::spawn(async move { me.work().await });
        }
        have
    }

    async fn work(self: Arc<Self>) {
        loop {
            self.drain().await;
            self.running.store(false, Ordering::SeqCst);
            // (One asked for while it stopped.)
            if self.queue.lock().unwrap().is_empty() || (self.deps.busy)() || self.running.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    }

    async fn drain(&self) {
        let mut waited = 0;
        loop {
            if (self.deps.busy)() {
                // (The live preview or a video has the render Dolphin: try again a little later, for
                // a minute at most; the page asks again when it shows the tiles.)
                waited += 1;
                if waited > 30 {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let batch: Vec<String> = {
                let mut q = self.queue.lock().unwrap();
                let n = q.len().min(BATCH);
                q.drain(..n).collect()
            };
            if batch.is_empty() {
                break;
            }
            let started = Instant::now();
            let made = self.render(&batch).await;
            match &made {
                Ok(done) => LOG.info(format!(
                    "{} of {} thumbnails in {} ms",
                    done.len(),
                    batch.len(),
                    started.elapsed().as_millis()
                )),
                Err(err) => LOG.warn(format!("Thumbnails: {err}")),
            }
            let done = made.unwrap_or_default();
            for sha in batch {
                let png = done.get(&sha).cloned();
                if png.is_none() {
                    self.failed.lock().unwrap().insert(sha.clone());
                }
                (self.deps.on_ready)(sha, png);
            }
        }
    }

    /// Makes the thumbnails of `batch` in one Dolphin: the ones made, by sha256.
    async fn render(&self, batch: &[String]) -> Result<BTreeMap<String, Vec<u8>>, String> {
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
            let requests: Vec<SlotRequest> =
                skins.iter().map(|s| SlotRequest { sha256: s.sha256.clone(), kind: s.kind, base_slot: s.base_slot }).collect();
            let mut data = Vec::new();
            let mut shots = Vec::new();
            for (sha, placed) in place(&fighters, &requests) {
                let Ok(p) = placed else { continue };
                let Ok(pac) = std::fs::read(library.pac_path(&sha)) else { continue };
                shots.push(Shot { sha256: sha, kind: p.kind, slot: p.slot, file_no: p.file_no });
                data.push(SkinData { placement: p, pac, csp: None, stc: None, bp: None });
            }
            let mut files = overlay_files(&vol, PPLUS_ROOT, &fighters, &data)?;
            files.extend(stage_files(&vol, &thumbs.join("stage"))?);
            Ok((shots, files))
        })
        .await?;
        let Some(first) = shots.first().cloned() else { return Ok(BTreeMap::new()) };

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

        let dolphin = (self.deps.launch)(overlay);
        let command_id = format!("skins-thumbs-{}", self.runs.fetch_add(1, Ordering::SeqCst) + 1);
        let mut comm = Map::new();
        comm.insert("mode".into(), json!("normal"));
        comm.insert("replay".into(), json!(replay_file.to_string_lossy()));
        comm.insert("preview".into(), json!(true));
        comm.insert("previewLoop".into(), json!(PREVIEW_LOOP_FROM));
        comm.insert("previewView".into(), json!({ "width": VIEW_WIDTH, "height": VIEW_HEIGHT, "fps": 60, "quality": VIEW_QUALITY }));
        comm.insert("previewKey".into(), json!(u32::from(KEY[0]) << 16 | u32::from(KEY[1]) << 8 | u32::from(KEY[2])));
        comm.insert("previewStill".into(), json!(true));
        comm.insert("previewFighter".into(), json!({ "port": 0, "kind": warm_up, "costume": 0 }));
        comm.insert("commandId".into(), json!(command_id));
        let result = self.shoot(&*dolphin, comm, &command_id, &shots).await;
        let _ = dolphin.close().await;
        result
    }

    async fn shoot(
        &self,
        dolphin: &dyn RenderDolphin,
        mut comm: Map<String, Value>,
        command_id: &str,
        shots: &[Shot],
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
        let deadline = Instant::now() + START_TIMEOUT;
        let port = loop {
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
        let mut made = BTreeMap::new();
        for shot in shots {
            if (self.deps.busy)() || !dolphin.is_open() {
                break;
            }
            let deadline = Instant::now() + PICK_TIMEOUT;
            comm.insert("previewFighter".into(), json!({ "port": 0, "kind": shot.kind, "costume": shot.file_no }));
            dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
            let frame = frames.after_hold(deadline).await;
            let Some(frame) = frame else {
                LOG.warn(format!("No picture of {} (fighter {}, slot {})", &shot.sha256[..12], shot.kind, shot.slot));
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
                    made.insert(shot.sha256.clone(), png);
                }
                Err(err) => LOG.warn(format!("Thumbnail of {}: {err}", &shot.sha256[..12])),
            }
        }
        Ok(made)
    }
}
