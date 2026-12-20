//! The Skins tab's previews (docs/design/skins.md §3): a fighter in one of its costumes, walking on a
//! stage, rendered by the game itself into a short video. The render Dolphin plays a made-up replay
//! (preview_replay.rs) with `"preview": true`; a costume file the card doesn't have (a skin being
//! tried) goes in through a card overlay (card_overlay.rs), never into the card.
//!
//! Videos are kept in `<userData>/skins/previews`, named by what makes them (the replay, the file
//! tried, the card), so a costume seen once shows at once the next time.

use crate::card_overlay::{write_card_overlay, CardFile};
use crate::costume_slots::{costume_file_path, knows_fighter, masq_path, parse_masq};
use crate::preview_replay::{build_preview_replay, PreviewSetup, PREVIEW_CLIP_END, PREVIEW_CLIP_START, PREVIEW_STAGES};
use crate::types::SkinPreviewRequest;
use futures::FutureExt;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_base::types::ReplayPlaybackState;
use serde_json::{json, Map};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

const LOG: Scope = Scope::new("skins/preview");

/// Project+'s folder on its card.
const PPLUS_ROOT: &str = "/Project+";
/// A preview whose Dolphin says nothing new for this long is given up (a boot or a game that
/// hangs). One takes about 2 s once the Dolphin is up, and its status moves all along.
const STALL: Duration = Duration::from_secs(20);
/// The preview's Dolphin stays this long for the next costume, then goes.
const IDLE_CLOSE: Duration = Duration::from_secs(120);
/// The videos kept (the oldest go).
const MAX_VIDEOS: usize = 200;
/// The largest costume file tried (P+'s biggest are about 3 MB).
const MAX_FILE: u64 = 32 * 1024 * 1024;

pub type LaunchPreview = Arc<dyn Fn(Option<CardOverlay>) -> Arc<dyn RenderDolphin> + Send + Sync>;

pub struct PreviewDeps {
    /// `<userData>/skins`.
    pub folder: String,
    /// The launcher's Project+ card (the netplay User folder's `Wii/sd.raw`).
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    /// The render Dolphin for a preview (DolphinManager::launch_skin_preview_dolphin).
    pub launch: LaunchPreview,
    /// A render of the queue runs: the render Dolphin is the queue's.
    pub render_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// How often the Dolphin's status is read.
    pub poll: Duration,
}

/// What a player's request answers when a newer one came while it waited.
pub const SUPERSEDED: &str = "superseded";
/// What a prefetch answers when a player's request is waiting.
pub const SKIPPED: &str = "skipped";
/// What a prefetch answers for a preview that failed before in this run.
pub const FAILED_BEFORE: &str = "failed before";

struct Prepared {
    replay: Vec<u8>,
    tried: Option<CardFile>,
    key: String,
    video: String,
    cached: bool,
}

/// A player's request counted as waiting (prefetches give way) until it is dropped.
struct Waiting<'a> {
    service: &'a SkinPreviewService,
    number: u64,
}

impl<'a> Waiting<'a> {
    fn new(service: &'a SkinPreviewService) -> Self {
        service.waiting.fetch_add(1, Ordering::SeqCst);
        let number = service.latest.fetch_add(1, Ordering::SeqCst) + 1;
        Waiting { service, number }
    }

    fn newest(&self) -> bool {
        self.service.latest.load(Ordering::SeqCst) == self.number
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.service.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct State {
    dolphin: Option<Arc<dyn RenderDolphin>>,
    /// Counts renders: an idle close set before the last one is not done.
    generation: u64,
}

pub struct SkinPreviewService {
    deps: PreviewDeps,
    /// One preview at a time: a second request waits for the first.
    turn: tokio::sync::Mutex<()>,
    state: Mutex<State>,
    /// The players' requests not yet at their turn.
    waiting: AtomicUsize,
    /// The number of the newest player's request.
    latest: AtomicU64,
    /// The keys of the previews that failed in this run.
    failed: Mutex<std::collections::HashSet<String>>,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn masq_numbers(card: &str, kind: u32) -> Result<Vec<u8>, String> {
    let Some(file) = masq_path(PPLUS_ROOT, kind) else { return Ok(Vec::new()) };
    let mut volume = Fat32Volume::open(card).map_err(|e| e.to_string())?;
    let data = volume.read_file(&file).map_err(|e| e.to_string());
    let _ = volume.close();
    Ok(parse_masq(&data?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl SkinPreviewService {
    pub fn new(deps: PreviewDeps) -> Arc<Self> {
        Arc::new(SkinPreviewService {
            deps,
            turn: tokio::sync::Mutex::new(()),
            state: Mutex::new(State::default()),
            waiting: AtomicUsize::new(0),
            latest: AtomicU64::new(0),
            failed: Mutex::new(std::collections::HashSet::new()),
        })
    }

    fn previews(&self) -> String {
        node_path::join(&[&self.deps.folder, "previews"])
    }

    /// How many costumes a fighter has on the CSS (its Masquerade list on the launcher's card).
    pub async fn slot_count(&self, kind: u32) -> Result<usize, String> {
        let card = (self.deps.card)();
        blocking(move || masq_numbers(&card, kind).map(|n| n.len())).await
    }

    /// The preview video of `req` (a path), rendered now unless it was before. One render at a
    /// time; a video made before answers at once, also while another is being made.
    ///
    /// A request the player made (not `prefetch`) that is no longer the newest by the time its turn
    /// comes answers [`SUPERSEDED`] without rendering: the player has picked something else since.
    /// A `prefetch` (the page making videos ahead while the tab is open) answers [`SKIPPED`] when a
    /// player's request is waiting, so it never holds one up by more than the render it is in.
    pub async fn preview(self: &Arc<Self>, req: SkinPreviewRequest) -> Result<String, String> {
        let started = Instant::now();
        let ticket = (!req.prefetch).then(|| Waiting::new(self));
        let prepared = self.prepare(&req).await?;
        if prepared.cached {
            return Ok(prepared.video);
        }
        // (One that failed this run is not made ahead again: a hang costs the stall's wait.)
        if req.prefetch && self.failed.lock().unwrap().contains(&prepared.key) {
            return Err(FAILED_BEFORE.into());
        }
        let _turn = self.turn.lock().await;
        match &ticket {
            Some(t) if !t.newest() => return Err(SUPERSEDED.into()),
            None if self.waiting.load(Ordering::SeqCst) > 0 => return Err(SKIPPED.into()),
            _ => {}
        }
        drop(ticket);
        let waited = started.elapsed();
        let what = format!("{}/{}{}{}", req.kind, req.slot, if req.file.is_some() { " (a file tried)" } else { "" }, if req.prefetch { " ahead" } else { "" });
        let key = prepared.key.clone();
        let result = self.render(prepared).await;
        if result.is_err() {
            self.failed.lock().unwrap().insert(key);
        }
        LOG.info(format!(
            "Preview {what}: {} in {} ms (waited {} ms for its turn)",
            if result.is_ok() { "made" } else { "failed" },
            started.elapsed().as_millis(),
            waited.as_millis()
        ));
        result
    }

    /// The request's replay, the file tried, its key and video; `cached` when the video is there.
    async fn prepare(&self, req: &SkinPreviewRequest) -> Result<Prepared, String> {
        if !knows_fighter(req.kind) || req.slot > 255 {
            return Err("Unknown fighter or costume.".into());
        }
        let setup = PreviewSetup { kind: req.kind as u8, costume: req.slot as u8, stage: PREVIEW_STAGES[0] };
        let replay = build_preview_replay(setup);
        let card = (self.deps.card)();
        let tried: Option<CardFile> = match &req.file {
            Some(file) => {
                let size = ppo_common::fs_stat::metadata_async(file).await.map_err(|e| e.to_string())?.len();
                if size > MAX_FILE {
                    return Err("That file is too large to be a costume.".into());
                }
                let path = self.slot_file(req.kind, req.slot).await?;
                let data = tokio::fs::read(file).await.map_err(|e| e.to_string())?;
                Some(CardFile { path, data })
            }
            None => None,
        };
        let card_meta = ppo_common::fs_stat::metadata_async(&card).await.map_err(|_| "Project+'s SD card is not set up yet. Play once, then try again.".to_string())?;
        let mtime = card_meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
        let mut hash = Sha256::new();
        hash.update(&replay);
        if let Some(t) = &tried {
            hash.update(Sha256::digest(&t.data));
            hash.update(t.path.as_bytes());
        }
        // (The card's plugin and files: a preview of another card's costumes is made again.)
        hash.update(format!("{}:{}", card_meta.len(), mtime).as_bytes());
        let key = hex(&hash.finalize())[..24].to_owned();
        let video = node_path::join(&[&self.previews(), &format!("{key}.mp4")]);
        let cached = ppo_common::fs_stat::metadata_async(&video).await.is_ok_and(|m| m.len() > 0);
        Ok(Prepared { replay, tried, key, video, cached })
    }

    async fn render(self: &Arc<Self>, prepared: Prepared) -> Result<String, String> {
        let Prepared { replay, tried, key, video, .. } = prepared;
        // (Made while this one waited for its turn.)
        if ppo_common::fs_stat::metadata_async(&video).await.is_ok_and(|m| m.len() > 0) {
            return Ok(video);
        }
        let folder = self.previews();
        if (self.deps.render_busy)() {
            return Err("A video is being made. Try again once it's done.".into());
        }
        ppo_common::fs_stat::create_dir_all_async(&folder).await.map_err(|e| e.to_string())?;
        let replay_file = node_path::join(&[&folder, &format!("{key}.brep")]);
        tokio::fs::write(&replay_file, &replay).await.map_err(|e| e.to_string())?;
        let overlay_file = node_path::join(&[&folder, &format!("{key}.overlay")]);
        let overlay = tried.map(|file| {
            let out = overlay_file.clone();
            let files = Arc::new(vec![file]);
            CardOverlay {
                key: key.clone(),
                write: Arc::new(move |card: String| {
                    let (out, files) = (out.clone(), files.clone());
                    async move {
                        blocking(move || write_card_overlay(Path::new(&card), &files, Path::new(&out)).map(|()| out)).await
                    }
                    .boxed()
                }),
            }
        });
        let result = self.render_video(overlay, &replay_file, &video, &key).await;
        let _ = tokio::fs::remove_file(&replay_file).await;
        let _ = tokio::fs::remove_file(&overlay_file).await;
        result?;
        let me = self.clone();
        tokio::spawn(async move { me.prune().await });
        Ok(video)
    }

    /// The costume file a fighter's CSS slot loads (its Masquerade list).
    async fn slot_file(&self, kind: u32, slot: u32) -> Result<String, String> {
        let card = (self.deps.card)();
        let numbers = blocking(move || masq_numbers(&card, kind)).await?;
        numbers
            .get(slot as usize)
            .and_then(|&n| costume_file_path(PPLUS_ROOT, kind, u32::from(n)))
            .ok_or_else(|| "That costume is not on the character select screen.".into())
    }

    async fn render_video(self: &Arc<Self>, overlay: Option<CardOverlay>, replay_file: &str, video: &str, command_id: &str) -> Result<(), String> {
        // (A Dolphin with another overlay, or none, starts again: the manager compares its settings.)
        let dolphin = (self.deps.launch)(overlay);
        let generation = {
            let mut state = self.state.lock().unwrap();
            state.dolphin = Some(dolphin.clone());
            state.generation += 1;
            state.generation
        };
        let part = format!("{video}.render.mp4");
        let mut comm = Map::new();
        comm.insert("mode".into(), json!("render"));
        comm.insert("output".into(), json!(part));
        comm.insert("height".into(), json!(480));
        comm.insert("preview".into(), json!(true));
        comm.insert("commandId".into(), json!(command_id));
        comm.insert("queue".into(), json!([{ "path": replay_file, "startFrame": PREVIEW_CLIP_START, "endFrame": PREVIEW_CLIP_END }]));
        let watched: Result<(), String> = async {
            dolphin.play(comm).await.map_err(|e| e.to_string())?;
            let mut last_text = String::new();
            let mut last_change = Instant::now();
            loop {
                if !dolphin.is_open() {
                    return Err("Dolphin closed while making the preview.".into());
                }
                let status = dolphin.read_status().await.map_err(|e| e.to_string())?;
                let text = serde_json::to_string(&status).unwrap_or_default();
                if text != last_text {
                    last_text = text;
                    last_change = Instant::now();
                } else if last_change.elapsed() > STALL {
                    LOG.warn(format!("Preview stalled at {text}"));
                    return Err("The preview stopped making progress.".into());
                }
                if let Some(status) = status.filter(|s| s.command_id.as_deref() == Some(command_id)) {
                    match status.state {
                        Some(ReplayPlaybackState::Error) => {
                            return Err(status.error.filter(|e| !e.is_empty()).unwrap_or_else(|| "Dolphin could not make the preview.".into()))
                        }
                        Some(ReplayPlaybackState::Ended) => break,
                        _ => {}
                    }
                }
                tokio::time::sleep(self.deps.poll).await;
            }
            tokio::fs::rename(&part, video).await.map_err(|e| e.to_string())
        }
        .await;
        if let Err(err) = watched {
            let _ = dolphin.close().await;
            let _ = tokio::fs::remove_file(&part).await;
            return Err(err);
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(IDLE_CLOSE).await;
            let dolphin = {
                let state = me.state.lock().unwrap();
                if state.generation != generation || (me.deps.render_busy)() {
                    return;
                }
                state.dolphin.clone()
            };
            if let Some(dolphin) = dolphin {
                if let Err(err) = dolphin.close().await {
                    LOG.warn(format!("Closing the preview Dolphin: {err}"));
                }
            }
        });
        Ok(())
    }

    async fn prune(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(self.previews()).await else { return };
        let mut files = Vec::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            if entry.file_name().to_string_lossy().ends_with(".mp4") {
                if let Ok(at) = entry.metadata().await.and_then(|m| m.modified()) {
                    files.push((at, entry.path()));
                }
            }
        }
        if files.len() <= MAX_VIDEOS {
            return;
        }
        files.sort();
        let extra = files.len() - MAX_VIDEOS;
        for (_, file) in files.into_iter().take(extra) {
            let _ = tokio::fs::remove_file(file).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
    use ppo_dolphin_base::error::DolphinResult;
    use ppo_dolphin_base::types::ReplayPlaybackStatus;
    use serde_json::Value;

    struct Played {
        comm: Map<String, Value>,
        overlay: Option<Vec<u8>>,
    }

    /// A render Dolphin that "renders" by writing the output file once played.
    struct Fake {
        card: String,
        overlay: Option<CardOverlay>,
        log: Arc<Mutex<Vec<Played>>>,
        status: Mutex<Option<ReplayPlaybackStatus>>,
    }

    impl RenderDolphin for Fake {
        fn play(&self, comm: Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
            async move {
                let overlay = match &self.overlay {
                    Some(o) => Some(std::fs::read((o.write)(self.card.clone()).await.unwrap()).unwrap()),
                    None => None,
                };
                std::fs::write(comm["output"].as_str().unwrap(), "video").unwrap();
                *self.status.lock().unwrap() = Some(ReplayPlaybackStatus {
                    command_id: comm["commandId"].as_str().map(String::from),
                    state: Some(ReplayPlaybackState::Ended),
                    ..Default::default()
                });
                self.log.lock().unwrap().push(Played { comm, overlay });
                Ok(())
            }
            .boxed()
        }
        fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
            async move { Ok(self.status.lock().unwrap().clone()) }.boxed()
        }
        fn is_open(&self) -> bool {
            true
        }
        fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
            async { Ok(()) }.boxed()
        }
    }

    fn setup(name: &str, busy: bool) -> (Arc<SkinPreviewService>, Arc<Mutex<Vec<Played>>>, std::path::PathBuf) {
        let tmp = std::env::temp_dir().join(format!("skin-preview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        ppo_common::fs_stat::create_dir_all(&tmp).unwrap();
        let card = tmp.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        // Mario's first three slots: files 00, 06, 03.
        let mut masq = vec![0u8; 102];
        masq[..8].copy_from_slice(&[0, 0, 9, 6, 1, 3, 0x0c, 0]);
        vol.write_file("/Project+/pf/info/costumeslots/00.masq", &masq).unwrap();
        vol.write_file("/Project+/pf/fighter/mario/FitMario06.pac", &pattern(4000, 1)).unwrap();
        vol.close().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let card = card.to_string_lossy().into_owned();
        let (c1, c2, l) = (card.clone(), card.clone(), log.clone());
        let service = SkinPreviewService::new(PreviewDeps {
            folder: tmp.to_string_lossy().into_owned(),
            card: Arc::new(move || c1.clone()),
            launch: Arc::new(move |overlay| Arc::new(Fake { card: c2.clone(), overlay, log: l.clone(), status: Mutex::new(None) })),
            render_busy: Arc::new(move || busy),
            poll: Duration::from_millis(1),
        });
        (service, log, tmp)
    }

    #[tokio::test]
    async fn counts_a_fighters_css_costumes() {
        let (service, _, tmp) = setup("count", false);
        assert_eq!(service.slot_count(0x00).await.unwrap(), 3);
        assert_eq!(service.slot_count(0x11).await.unwrap(), 0);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[tokio::test]
    async fn renders_a_stock_costume_once_then_gives_the_kept_video() {
        let (service, log, tmp) = setup("stock", false);
        let req = SkinPreviewRequest { kind: 0, slot: 1, file: None, prefetch: false };
        let a = service.preview(req.clone()).await.unwrap();
        let b = service.preview(req).await.unwrap();
        assert_eq!(a, b);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "video");
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].comm["mode"], "render");
        assert_eq!(log[0].comm["preview"], true);
        assert_eq!(log[0].comm["height"], 480);
        assert_eq!(log[0].comm["queue"].as_array().unwrap().len(), 1);
        assert!(log[0].overlay.is_none());
        drop(log);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[tokio::test]
    async fn puts_a_tried_file_in_the_slots_costume_file_through_an_overlay() {
        let (service, log, tmp) = setup("tried", false);
        let skin = tmp.join("skin.pac");
        std::fs::write(&skin, pattern(9000, 7)).unwrap();
        service.preview(SkinPreviewRequest { kind: 0, slot: 1, file: Some(skin.to_string_lossy().into_owned()), prefetch: false }).await.unwrap();
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 1);
        let overlay = log[0].overlay.as_ref().unwrap();
        assert_eq!(&overlay[..8], b"BOSDOVL1");
        // (The overlay holds the file's bytes: a slot's file is replaced, nothing written into the card.)
        let first = &pattern(9000, 7)[..512];
        assert!(overlay.windows(512).any(|w| w == first));
        drop(log);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[tokio::test]
    async fn a_prefetch_makes_the_video_a_request_then_gets_at_once() {
        let (service, log, tmp) = setup("ahead", false);
        service.preview(SkinPreviewRequest { kind: 0, slot: 2, file: None, prefetch: true }).await.unwrap();
        service.preview(SkinPreviewRequest { kind: 0, slot: 2, file: None, prefetch: false }).await.unwrap();
        assert_eq!(log.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[tokio::test]
    async fn an_older_request_gives_way_to_a_newer_one_and_a_prefetch_to_both() {
        let (service, log, tmp) = setup("newest", false);
        let turn = service.turn.lock().await;
        let (s1, s2, s3) = (service.clone(), service.clone(), service.clone());
        let ahead = tokio::spawn(async move { s3.preview(SkinPreviewRequest { kind: 0, slot: 0, file: None, prefetch: true }).await });
        tokio::task::yield_now().await;
        let older = tokio::spawn(async move { s1.preview(SkinPreviewRequest { kind: 0, slot: 1, file: None, prefetch: false }).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let newer = tokio::spawn(async move { s2.preview(SkinPreviewRequest { kind: 0, slot: 2, file: None, prefetch: false }).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(turn);
        assert_eq!(older.await.unwrap().unwrap_err(), SUPERSEDED);
        assert!(newer.await.unwrap().is_ok());
        assert_eq!(ahead.await.unwrap().unwrap_err(), SKIPPED);
        assert_eq!(log.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[tokio::test]
    async fn refuses_while_a_render_runs_and_slots_past_the_list() {
        let (service, _, tmp) = setup("busy", true);
        assert!(service.preview(SkinPreviewRequest { kind: 0, slot: 2, file: None, prefetch: false }).await.is_err());
        let skin = tmp.join("skin.pac");
        std::fs::write(&skin, pattern(100, 7)).unwrap();
        let err = service.preview(SkinPreviewRequest { kind: 0, slot: 7, file: Some(skin.to_string_lossy().into_owned()), prefetch: false }).await.unwrap_err();
        assert_eq!(err, "That costume is not on the character select screen.");
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
