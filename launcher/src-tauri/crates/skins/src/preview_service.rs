//! The Skins tab's preview (docs/design/skins.md §3): a fighter in one of its costumes, walking on a
//! stage, played by the game itself in the render Dolphin and shown live in the page (§3.5).
//!
//! One preview match runs while the tab is open: the render Dolphin plays a made-up replay
//! (preview_replay.rs) with `"preview": true`, its frames over and over (`previewLoop`), and serves
//! its picture on 127.0.0.1 (`previewView`; the status' `viewPort`), which the page shows in an
//! `<img>`. A pick writes the same request again with another `previewFighter`: the game swaps the
//! fighter in the running match (well under a second). A costume file the card doesn't have (a skin
//! being tried) goes in through a card overlay (card_overlay.rs), never into the card; another file,
//! or none after one, starts the match again with its overlay. So does a stage (ppo-stages' preview, [`OnStage`]).

use crate::card_overlay::{write_card_overlay, CardFile};
use crate::costume_slots::{costume_file_path, knows_fighter, masq_path, parse_masq};
use crate::preview_replay::{build_preview_replay, PreviewSetup, PREVIEW_LOOP_FROM, PREVIEW_STAGES};
use crate::types::SkinPreviewRequest;
use futures::FutureExt;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_base::types::ReplayPlaybackState;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOG: Scope = Scope::new("skins/preview");

/// Project+'s folder on its card.
const PPLUS_ROOT: &str = "/Project+";
/// The preview's match must be showing by then (the Dolphin's boot and the match's load).
const START_TIMEOUT: Duration = Duration::from_secs(90);
/// The largest costume file tried (P+'s biggest are about 3 MB).
const MAX_FILE: u64 = 32 * 1024 * 1024;
/// The picture served: the page's preview box, zoomed past the HUD, on a high-DPI screen.
const VIEW_WIDTH: u32 = 854;
const VIEW_HEIGHT: u32 = 480;
const VIEW_FPS: u32 = 60;

/// What a pick answers when a newer one came while it waited (the page drops it).
pub const SUPERSEDED: &str = "superseded";
/// What a preview answers while a render of the queue runs (the render Dolphin is the queue's).
pub const RENDER_BUSY: &str = "A video is being made. Try again once it's done.";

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
    /// How often the Dolphin's status is read while the match starts.
    pub poll: Duration,
}

/// A stage to show the fighter on, with the card's files that make it what it is.
pub struct OnStage {
    /// Its id (`srStageKind`).
    pub stage: u16,
    pub files: Vec<CardFile>,
}

/// The preview match running.
struct Live {
    dolphin: Arc<dyn RenderDolphin>,
    /// Its request (the comm file's), written again with each pick.
    comm: Map<String, Value>,
    /// The file tried in it (its overlay's key), if any.
    tried: Option<String>,
    url: String,
    /// The match's frame when last read at a pick, and since when it has been that (STUCK).
    frame: Option<(u64, Instant)>,
}

/// A match whose frame has not moved for this long at a pick is started again (a fighter's file
/// the game could not open left it waiting for good, and every pick after it went nowhere).
const STUCK: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };

pub struct SkinPreviewService {
    deps: PreviewDeps,
    live: tokio::sync::Mutex<Option<Live>>,
    /// Counts the picks: one that waited while a newer came is dropped.
    latest: AtomicU64,
    /// Counts the matches started (each its own commandId).
    started: AtomicU64,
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

/// A pick in the match: the costume's number, the slot's in the fighter's Masquerade list (the
/// game loads Fit<Name><number>.pac: a slot is not its number past the first few).
fn fighter(kind: u32, costume: u32) -> Value {
    json!({ "port": 0, "kind": kind, "costume": costume })
}

impl SkinPreviewService {
    pub fn new(deps: PreviewDeps) -> Arc<Self> {
        Arc::new(SkinPreviewService { deps, live: tokio::sync::Mutex::new(None), latest: AtomicU64::new(0), started: AtomicU64::new(0) })
    }

    fn previews(&self) -> String {
        node_path::join(&[&self.deps.folder, "previews"])
    }

    /// How many costumes a fighter has on the CSS (its Masquerade list on the launcher's card).
    pub async fn slot_count(&self, kind: u32) -> Result<usize, String> {
        let card = (self.deps.card)();
        blocking(move || masq_numbers(&card, kind).map(|n| n.len())).await
    }

    /// Shows `req` in the preview match (started now if none runs, or another file is tried):
    /// the address of its picture. A pick that waited while a newer one came answers [`SUPERSEDED`].
    pub async fn show(&self, req: SkinPreviewRequest) -> Result<String, String> {
        self.show_on(req, None).await
    }

    /// [`Self::show`], on `stage` (none: the previews' own).
    pub async fn show_on(&self, req: SkinPreviewRequest, stage: Option<OnStage>) -> Result<String, String> {
        if !knows_fighter(req.kind) || req.slot > 255 {
            return Err("Unknown fighter or costume.".into());
        }
        let number = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        let mut live = self.live.lock().await;
        if self.latest.load(Ordering::SeqCst) != number {
            return Err(SUPERSEDED.into());
        }
        let started = Instant::now();
        // (A fighter with no list, or a card not read: the slot itself; the start says why.)
        let card = (self.deps.card)();
        let kind = req.kind;
        let costume = match blocking(move || masq_numbers(&card, kind)).await {
            Ok(numbers) if !numbers.is_empty() => u32::from(
                *numbers.get(req.slot as usize).ok_or_else(|| "That costume is not on the character select screen.".to_string())?,
            ),
            _ => req.slot,
        };
        let mut tried = Vec::from_iter(match &req.file {
            Some(file) => Some(self.tried_file(file, req.kind, req.slot).await?),
            None => None,
        });
        let on = stage.as_ref().map_or(PREVIEW_STAGES[0], |s| s.stage);
        tried.extend(stage.into_iter().flat_map(|s| s.files));
        let tried_key = (!tried.is_empty() || on != PREVIEW_STAGES[0]).then(|| {
            let sha = tried.iter().fold(Sha256::new().chain_update(on.to_be_bytes()), |s, t| s.chain_update(t.path.as_bytes()).chain_update(&t.data));
            hex(&sha.finalize())[..24].to_owned()
        });
        // A pick in the match running: the same request with the new fighter.
        if let Some(running) = live.as_mut().filter(|l| l.dolphin.is_open() && l.tried == tried_key) {
            let status = running.dolphin.read_status().await.ok().flatten();
            let frame = status.and_then(|s| s.raw_field("frame").as_ref().and_then(Value::as_u64));
            let stuck = matches!((frame, running.frame), (Some(f), Some((g, since))) if f == g && since.elapsed() > STUCK);
            if !stuck {
                if frame.is_some() && frame != running.frame.map(|(f, _)| f) {
                    running.frame = frame.map(|f| (f, Instant::now()));
                }
                running.comm.insert("previewFighter".into(), fighter(req.kind, costume));
                running.dolphin.play(running.comm.clone()).await.map_err(|e| e.to_string())?;
                return Ok(running.url.clone());
            }
            LOG.warn(format!("Preview: the match has stood at frame {} for over {} s; starting it again", frame.unwrap_or(0), STUCK.as_secs()));
        }
        if let Some(old) = live.take() {
            let _ = old.dolphin.close().await;
        }
        let what = format!("{}/{}{}", req.kind, req.slot, if tried.is_empty() { "" } else { " (a file tried)" });
        let result = self.start(&req, on, costume, tried, tried_key).await;
        LOG.info(format!(
            "Preview {what}: {} in {} ms",
            if result.is_ok() { "started" } else { "failed" },
            started.elapsed().as_millis()
        ));
        let next = result?;
        let url = next.url.clone();
        *live = Some(next);
        Ok(url)
    }

    /// A preview match runs (or a pick is being made): the render Dolphin is the preview's.
    pub fn is_live(&self) -> bool {
        self.live.try_lock().map(|l| l.as_ref().is_some_and(|l| l.dolphin.is_open())).unwrap_or(true)
    }

    /// The tab closed: the preview's Dolphin goes.
    pub async fn stop(&self) {
        if let Some(live) = self.live.lock().await.take() {
            if let Err(err) = live.dolphin.close().await {
                LOG.warn(format!("Closing the preview Dolphin: {err}"));
            }
        }
    }

    /// A costume file tried in a slot: the card file that slot loads, with the file's bytes.
    async fn tried_file(&self, file: &str, kind: u32, slot: u32) -> Result<CardFile, String> {
        let size = ppo_common::fs_stat::metadata_async(file).await.map_err(|e| e.to_string())?.len();
        if size > MAX_FILE {
            return Err("That file is too large to be a costume.".into());
        }
        let card = (self.deps.card)();
        let numbers = blocking(move || masq_numbers(&card, kind)).await?;
        let path = numbers
            .get(slot as usize)
            .and_then(|&n| costume_file_path(PPLUS_ROOT, kind, u32::from(n)))
            .ok_or_else(|| "That costume is not on the character select screen.".to_string())?;
        let data = tokio::fs::read(file).await.map_err(|e| e.to_string())?;
        Ok(CardFile { path, data })
    }

    async fn start(&self, req: &SkinPreviewRequest, stage: u16, costume: u32, tried: Vec<CardFile>, tried_key: Option<String>) -> Result<Live, String> {
        if (self.deps.render_busy)() {
            return Err(RENDER_BUSY.into());
        }
        let card = (self.deps.card)();
        ppo_common::fs_stat::metadata_async(&card).await.map_err(|_| "Project+'s SD card is not set up yet. Play once, then try again.".to_string())?;
        let folder = self.previews();
        ppo_common::fs_stat::create_dir_all_async(&folder).await.map_err(|e| e.to_string())?;
        let replay = build_preview_replay(PreviewSetup { kind: req.kind as u8, costume: req.slot as u8, stage });
        let replay_file = node_path::join(&[&folder, "live.brep"]);
        tokio::fs::write(&replay_file, &replay).await.map_err(|e| e.to_string())?;
        let overlay = (!tried.is_empty()).then(|| {
            let out = node_path::join(&[&folder, "live.overlay"]);
            let files = Arc::new(tried);
            CardOverlay {
                key: tried_key.clone().unwrap_or_default(),
                write: Arc::new(move |card: String| {
                    let (out, files) = (out.clone(), files.clone());
                    async move { blocking(move || write_card_overlay(Path::new(&card), &files, Path::new(&out)).map(|()| out)).await }.boxed()
                }),
            }
        });
        // (A Dolphin with another overlay, or none, starts again: the manager compares its settings.)
        let dolphin = (self.deps.launch)(overlay);
        let command_id = format!("skins-live-{}", self.started.fetch_add(1, Ordering::SeqCst) + 1);
        let mut comm = Map::new();
        comm.insert("mode".into(), json!("normal"));
        comm.insert("replay".into(), json!(replay_file));
        comm.insert("preview".into(), json!(true));
        comm.insert("previewLoop".into(), json!(PREVIEW_LOOP_FROM));
        comm.insert("previewView".into(), json!({ "width": VIEW_WIDTH, "height": VIEW_HEIGHT, "fps": VIEW_FPS }));
        comm.insert("previewFighter".into(), fighter(req.kind, costume));
        comm.insert("commandId".into(), json!(command_id));
        let port = async {
            dolphin.play(comm.clone()).await.map_err(|e| e.to_string())?;
            let deadline = Instant::now() + START_TIMEOUT;
            loop {
                if !dolphin.is_open() {
                    return Err("Dolphin closed while starting the preview.".to_string());
                }
                let status = dolphin.read_status().await.map_err(|e| e.to_string())?;
                if let Some(status) = status.filter(|s| s.command_id.as_deref() == Some(command_id.as_str())) {
                    if status.state == Some(ReplayPlaybackState::Error) {
                        return Err(status.error.filter(|e| !e.is_empty()).unwrap_or_else(|| "Dolphin could not show the preview.".into()));
                    }
                    let port = status.raw_field("viewPort").as_ref().and_then(Value::as_u64);
                    if let (Some(port), Some(ReplayPlaybackState::Playing)) = (port, status.state) {
                        return Ok(port);
                    }
                }
                if Instant::now() > deadline {
                    return Err("The preview did not start.".to_string());
                }
                tokio::time::sleep(self.deps.poll).await;
            }
        }
        .await;
        match port {
            Ok(port) => Ok(Live { dolphin, comm, tried: tried_key, url: format!("http://127.0.0.1:{port}/{command_id}"), frame: None }),
            Err(err) => {
                let _ = dolphin.close().await;
                Err(err)
            }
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
    use std::sync::Mutex;

    struct Played {
        comm: Map<String, Value>,
        overlay: Option<Vec<u8>>,
    }

    /// A render Dolphin that shows the preview on port 4242 once played.
    struct Fake {
        card: String,
        overlay: Option<CardOverlay>,
        log: Arc<Mutex<Vec<Played>>>,
        status: Mutex<Option<Value>>,
        open: Arc<Mutex<bool>>,
        /// The match's frame in its status (none: not given).
        frame: Arc<Mutex<Option<u64>>>,
    }

    impl RenderDolphin for Fake {
        fn play(&self, comm: Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
            async move {
                let overlay = match &self.overlay {
                    Some(o) => Some(std::fs::read((o.write)(self.card.clone()).await.unwrap()).unwrap()),
                    None => None,
                };
                let raw = json!({ "commandId": comm["commandId"], "state": "playing", "viewPort": 4242 });
                *self.status.lock().unwrap() = Some(raw);
                self.log.lock().unwrap().push(Played { comm, overlay });
                Ok(())
            }
            .boxed()
        }
        fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
            async move {
                let mut raw = self.status.lock().unwrap().clone();
                if let (Some(raw), Some(frame)) = (raw.as_mut(), *self.frame.lock().unwrap()) {
                    raw["frame"] = json!(frame);
                }
                Ok(raw.map(ReplayPlaybackStatus::from_raw))
            }
            .boxed()
        }
        fn is_open(&self) -> bool {
            *self.open.lock().unwrap()
        }
        fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
            *self.open.lock().unwrap() = false;
            async { Ok(()) }.boxed()
        }
    }

    struct Rig {
        service: Arc<SkinPreviewService>,
        log: Arc<Mutex<Vec<Played>>>,
        launched: Arc<Mutex<usize>>,
        frame: Arc<Mutex<Option<u64>>>,
        tmp: std::path::PathBuf,
    }

    fn setup(name: &str, busy: bool) -> Rig {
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
        let launched = Arc::new(Mutex::new(0));
        let card = card.to_string_lossy().into_owned();
        let frame = Arc::new(Mutex::new(None));
        let (c1, c2, l, n, fr) = (card.clone(), card.clone(), log.clone(), launched.clone(), frame.clone());
        let service = SkinPreviewService::new(PreviewDeps {
            folder: tmp.to_string_lossy().into_owned(),
            card: Arc::new(move || c1.clone()),
            launch: Arc::new(move |overlay| {
                *n.lock().unwrap() += 1;
                Arc::new(Fake { card: c2.clone(), overlay, log: l.clone(), status: Mutex::new(None), open: Arc::new(Mutex::new(true)), frame: fr.clone() })
            }),
            render_busy: Arc::new(move || busy),
            poll: Duration::from_millis(1),
        });
        Rig { service, log, launched, frame, tmp }
    }

    fn req(kind: u32, slot: u32, file: Option<&Path>) -> SkinPreviewRequest {
        SkinPreviewRequest { kind, slot, file: file.map(|f| f.to_string_lossy().into_owned()) }
    }

    #[tokio::test]
    async fn counts_a_fighters_css_costumes() {
        let rig = setup("count", false);
        assert_eq!(rig.service.slot_count(0x00).await.unwrap(), 3);
        assert_eq!(rig.service.slot_count(0x11).await.unwrap(), 0);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn starts_one_live_match_and_swaps_the_fighter_in_it() {
        let rig = setup("live", false);
        let url = rig.service.show(req(0, 1, None)).await.unwrap();
        assert_eq!(url, "http://127.0.0.1:4242/skins-live-1");
        assert_eq!(rig.service.show(req(7, 2, None)).await.unwrap(), url);
        assert_eq!(*rig.launched.lock().unwrap(), 1);
        let log = rig.log.lock().unwrap();
        assert_eq!(log.len(), 2);
        let first = &log[0].comm;
        assert_eq!(first["mode"], "normal");
        assert_eq!(first["preview"], true);
        assert_eq!(first["previewLoop"], PREVIEW_LOOP_FROM);
        assert_eq!(first["previewView"]["height"], VIEW_HEIGHT);
        // (Mario's slot 1 is his costume 06: the number goes to the game.)
        assert_eq!(first["previewFighter"], json!({ "port": 0, "kind": 0, "costume": 6 }));
        // (The pick: the same request, another fighter; one with no list on the card: the slot.)
        assert_eq!(log[1].comm["commandId"], first["commandId"]);
        assert_eq!(log[1].comm["previewFighter"], json!({ "port": 0, "kind": 7, "costume": 2 }));
        assert!(log[0].overlay.is_none());
        drop(log);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn a_tried_file_starts_the_match_again_through_an_overlay_and_none_after_it_too() {
        let rig = setup("tried", false);
        let skin = rig.tmp.join("skin.pac");
        std::fs::write(&skin, pattern(9000, 7)).unwrap();
        rig.service.show(req(0, 0, None)).await.unwrap();
        let url = rig.service.show(req(0, 1, Some(&skin))).await.unwrap();
        assert_eq!(url, "http://127.0.0.1:4242/skins-live-2");
        // (Another costume of the same fighter, the file still tried: the same match.)
        rig.service.show(req(0, 1, Some(&skin))).await.unwrap();
        rig.service.show(req(0, 2, None)).await.unwrap();
        assert_eq!(*rig.launched.lock().unwrap(), 3);
        let log = rig.log.lock().unwrap();
        let overlay = log[1].overlay.as_ref().unwrap();
        assert_eq!(&overlay[..8], b"BOSDOVL1");
        // (The overlay holds the file's bytes: a slot's file is replaced, nothing written into the card.)
        let first = &pattern(9000, 7)[..512];
        assert!(overlay.windows(512).any(|w| w == first));
        assert!(log[3].overlay.is_none());
        drop(log);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn a_slot_past_the_fighters_list_is_refused() {
        let rig = setup("past", false);
        rig.service.show(req(0, 2, None)).await.unwrap();
        assert_eq!(rig.service.show(req(0, 3, None)).await.unwrap_err(), "That costume is not on the character select screen.");
        assert_eq!(rig.log.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn a_match_that_stopped_moving_starts_again_at_the_next_pick() {
        let rig = setup("stuck", false);
        rig.service.show(req(0, 0, None)).await.unwrap();
        *rig.frame.lock().unwrap() = Some(900);
        rig.service.show(req(0, 1, None)).await.unwrap();
        // (Moving: the same match.)
        *rig.frame.lock().unwrap() = Some(960);
        rig.service.show(req(0, 2, None)).await.unwrap();
        assert_eq!(*rig.launched.lock().unwrap(), 1);
        tokio::time::sleep(STUCK + Duration::from_millis(50)).await;
        let url = rig.service.show(req(0, 1, None)).await.unwrap();
        assert_eq!(url, "http://127.0.0.1:4242/skins-live-2");
        assert_eq!(*rig.launched.lock().unwrap(), 2);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn an_older_pick_gives_way_to_a_newer_one() {
        let rig = setup("newest", false);
        rig.service.show(req(0, 0, None)).await.unwrap();
        let held = rig.service.live.lock().await;
        let (s1, s2) = (rig.service.clone(), rig.service.clone());
        let older = tokio::spawn(async move { s1.show(req(1, 0, None)).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let newer = tokio::spawn(async move { s2.show(req(2, 0, None)).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(held);
        assert_eq!(older.await.unwrap().unwrap_err(), SUPERSEDED);
        assert!(newer.await.unwrap().is_ok());
        assert_eq!(rig.log.lock().unwrap().len(), 2);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn refuses_while_a_render_runs_and_slots_past_the_list() {
        let rig = setup("busy", true);
        assert_eq!(rig.service.show(req(0, 2, None)).await.unwrap_err(), RENDER_BUSY);
        let skin = rig.tmp.join("skin.pac");
        std::fs::write(&skin, pattern(100, 7)).unwrap();
        let err = rig.service.show(req(0, 7, Some(&skin))).await.unwrap_err();
        assert_eq!(err, "That costume is not on the character select screen.");
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }

    #[tokio::test]
    async fn stop_closes_the_dolphin_and_the_next_pick_starts_again() {
        let rig = setup("stop", false);
        rig.service.show(req(0, 0, None)).await.unwrap();
        rig.service.stop().await;
        rig.service.show(req(0, 1, None)).await.unwrap();
        assert_eq!(*rig.launched.lock().unwrap(), 2);
        std::fs::remove_dir_all(rig.tmp).unwrap();
    }
}
