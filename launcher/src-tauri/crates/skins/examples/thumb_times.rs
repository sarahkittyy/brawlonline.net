//! Times the library's thumbnails (thumbnail_service.rs) with a real Dolphin, without the launcher:
//!
//!   cargo run --release -p ppo-skins --example thumb_times -- <userData> <sd.raw> <Dolphin.exe> <args.txt>
//!
//! `userData` holds `skins/library.json` and its files (a copy: its thumbs are written there);
//! `args.txt` the render Dolphin's command line, one argument to a line (the launcher's log has it),
//! without the overlay's and `-i`. With a folder after it, the skins are photographed and get
//! the pictures the launcher makes for skins without any: `<name>.csp.png`, `.stc.png` and `.bp.png`.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_dolphin_base::error::{DolphinError, DolphinResult};
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_base::types::ReplayPlaybackStatus;
use ppo_skins::import::encode_png;
use ppo_skins::library::Library;
use ppo_skins::portraits::portraits;
use ppo_skins::thumbnail_service::{ThumbDeps, ThumbnailService};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Runner {
    exe: String,
    args: Vec<String>,
    card: String,
    comm: PathBuf,
    overlay: CardOverlay,
    child: Mutex<Option<Child>>,
}

impl RenderDolphin for Runner {
    fn play(&self, comm: Map<String, Value>) -> BoxFuture<'_, DolphinResult<()>> {
        async move {
            let io = |e: std::io::Error| DolphinError::new(e.to_string());
            // (Whole, or Dolphin may read half of it.)
            let tmp = self.comm.with_extension("tmp");
            std::fs::write(&tmp, Value::Object(comm).to_string()).map_err(io)?;
            std::fs::rename(&tmp, &self.comm).map_err(io)?;
            if self.child.lock().unwrap().is_none() {
                let overlay = (self.overlay.write)(self.card.clone()).await.map_err(DolphinError::new)?;
                let child = Command::new(&self.exe)
                    .args(&self.args)
                    .args(["-C", &format!("Dolphin.Core.WiiSDCardOverlay={overlay}"), "-i"])
                    .arg(&self.comm)
                    .spawn()
                    .map_err(io)?;
                *self.child.lock().unwrap() = Some(child);
            }
            Ok(())
        }
        .boxed()
    }
    fn read_status(&self) -> BoxFuture<'_, DolphinResult<Option<ReplayPlaybackStatus>>> {
        let raw = std::fs::read(format!("{}.status.json", self.comm.display())).ok();
        async move { Ok(raw.and_then(|r| serde_json::from_slice(&r).ok()).map(ReplayPlaybackStatus::from_raw)) }.boxed()
    }
    fn is_open(&self) -> bool {
        self.child.lock().unwrap().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }
    fn close(&self) -> BoxFuture<'_, DolphinResult<()>> {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        async { Ok(()) }.boxed()
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (Some([user_data, card, exe, args]), photos) = (a.first_chunk(), a.get(4).map(PathBuf::from)) else {
        panic!("<userData> <sd.raw> <Dolphin.exe> <args.txt> [<photos>]")
    };
    let user_data = PathBuf::from(user_data);
    let args: Vec<String> = std::fs::read_to_string(args).unwrap().lines().map(str::to_owned).collect();
    let library = Library::open(&user_data);
    let shas: Vec<String> = library.all().iter().map(|s| s.sha256.clone()).collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (c, exe, comm) = (card.clone(), exe.clone(), user_data.join("thumb-times.json"));
    let service = ThumbnailService::new(ThumbDeps {
        user_data: user_data.clone(),
        card: Arc::new({
            let card = card.clone();
            move || card.clone()
        }),
        launch: Arc::new(move |overlay, lines| {
            let mut args = args.clone();
            args.extend(["-C".into(), format!("Graphics.Settings.InternalResolution={}", lines.div_ceil(528))]);
            let _ = std::fs::remove_file(format!("{}.status.json", comm.display()));
            Arc::new(Runner { exe: exe.clone(), args, card: c.clone(), comm: comm.clone(), overlay, child: Mutex::new(None) })
        }),
        busy: Arc::new(|| false),
        playing: Arc::new(|| false),
        on_ready: Arc::new({
            let tx = tx.clone();
            move |sha, png| {
                let _ = tx.send((sha, png.map(|p| p.len())));
            }
        }),
        on_photos: Arc::new({
            let out = photos.clone().unwrap_or_default();
            move |sha, photos| {
                let name = library.get(&sha).map_or(sha.clone(), |s| s.name.clone());
                let made = photos.as_ref().and_then(portraits);
                for (what, picture) in ["csp", "stc", "bp"].iter().zip(made.iter().flatten()) {
                    std::fs::write(out.join(format!("{name}.{what}.png")), encode_png(picture).unwrap()).unwrap();
                }
                let _ = tx.send((sha, made.map(|m| m[0].rgba.len())));
            }
        }),
    });
    let started = Instant::now();
    let have = match &photos {
        Some(out) => {
            ppo_common::fs_stat::create_dir_all(out).unwrap();
            service.photograph(&shas, false);
            0
        }
        None => service.request(&shas).len(),
    };
    println!("{} skins, {have} made before", shas.len());
    for _ in have..shas.len() {
        let (sha, size) = rx.recv().await.unwrap();
        println!("{:6} ms  {}  {size:?} bytes", started.elapsed().as_millis(), &sha[..12]);
    }
    // (The Dolphin closes after the last one is told.)
    tokio::time::sleep(Duration::from_secs(1)).await;
}
