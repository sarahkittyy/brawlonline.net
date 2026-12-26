//! Draws the pictures of a library's skins as the launcher does (art_service.rs), and says how long each took:
//!
//!   cargo run --release -p ppo-skins --example art_times -- <userData> <out folder>
//!
//! `userData` holds `skins/library.json` and its files, which are only read. Each skin gets `<name>.csp.png`,
//! `.stc.png` and `.bp.png` in the folder.

use ppo_skins::art::KINDS;
use ppo_skins::art_service::{draw, ArtDeps, ArtService};
use ppo_skins::import::encode_png;
use ppo_skins::library::Library;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[tokio::main]
async fn main() {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [user_data, out] = &a[..] else { panic!("<userData> <out folder>") };
    ppo_common::fs_stat::create_dir_all(out).unwrap();
    let library = Library::open(user_data);
    let shas: Vec<String> = library.all().iter().map(|s| s.sha256.clone()).collect();
    let (told, mut drawn) = tokio::sync::mpsc::unbounded_channel();
    let of = user_data.clone();
    let service = ArtService::new(ArtDeps {
        draw: Arc::new(move |sha| draw(&of, sha)),
        playing: Arc::new(|| false),
        on_drawn: Arc::new(move |sha, art| {
            let _ = told.send((sha, art));
        }),
    });
    let started = Instant::now();
    service.make(&shas, false);
    for _ in &shas {
        let (sha, art) = drawn.recv().await.unwrap();
        let name = library.get(&sha).map_or(sha.clone(), |s| s.name.clone());
        println!("{:6} ms  {name}{}", started.elapsed().as_millis(), if art.is_some() { "" } else { ": no pictures" });
        let file: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        for (kind, picture) in KINDS.iter().zip(art.iter().flatten()) {
            std::fs::write(out.join(format!("{file}.{}.{kind}.png", &sha[..6])), encode_png(picture).unwrap()).unwrap();
        }
    }
}
