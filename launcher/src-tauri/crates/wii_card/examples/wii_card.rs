//! Makes a card for a Wii as the launcher does, of the real release:
//!
//!     cargo run -p ppo-wii-card --example wii_card -- <Project+ sd.raw> <folder> <online|offline> <lag|less-lag> [user_data]
//!     cargo run -p ppo-wii-card --example wii_card -- list     the releases' `files` (card.rs `official`, `official_lite`)
//!
//! `FREE_BYTES=1970000000`: as on a card with that much room.

use ppo_dolphin_install::fetch::{NodeFetch, WithLocalFiles};
use ppo_dolphin_install::remote_zip::{open_remote_zip, OpenRemoteZip};
use ppo_skins::card_list::PlayerFiles;
use ppo_skins::library_setup::ConsoleCard;
use ppo_wii_card::card::{knows_slots, list_hash, make, official, official_lite, Kind, Make};
use std::path::Path;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let release = official();
    if args == ["list"] {
        for release in [release, official_lite()] {
            let zip = open_remote_zip(&release.url, OpenRemoteZip::default()).await.unwrap();
            println!("{} {}", list_hash(&zip.entries), release.url);
        }
        return;
    }
    let online = args[2] == "online";
    let website = std::env::var("PPO_WEBSITE").unwrap_or("https://brawlonline.net".into());
    let mut player = PlayerFiles::default();
    if let Some(user_data) = args.get(4) {
        let slots = !online || knows_slots(&website, args[3] == "less-lag", &WithLocalFiles(&NodeFetch), None).await.unwrap();
        let skins = ppo_skins::library_setup::console_files(user_data.as_ref(), args[0].as_ref(), ConsoleCard { online, slots }, None).unwrap();
        println!("{} skins, {} files; left out: {:?}", skins.on, skins.files.len(), skins.left_out);
        (player.files, player.hosted) = (skins.files, skins.hosted);
    }
    let free: Option<f64> = std::env::var("FREE_BYTES").ok().map(|n| n.parse().unwrap());
    let free_bytes = move |_: &str| -> ppo_dolphin_install::BoxFuture<'static, Option<f64>> { Box::pin(async move { free }) };
    let started = std::time::Instant::now();
    let made = make(Make {
        release: &release,
        lite: &official_lite(),
        website: &website,
        fetch: &WithLocalFiles(&NodeFetch),
        card: Path::new(&args[0]),
        player,
        kind: Kind { online, less_lag: args[3] == "less-lag" },
        user: None,
        to: Path::new(&args[1]),
        signal: None,
        free_bytes: free.is_some().then_some(&free_bytes),
        progress: &|_| {},
    })
    .await;
    println!("{made:?} in {:.1} s", started.elapsed().as_secs_f64());
}
