//! The Skins page's downloads from the command line, for tests and to look at a mod:
//!
//!     cargo run -p ppo-skins --example try_mods -- hd <netplay User> <build> [<catalog>]   a game's HD textures installed, from another games store
//!     ... -- pack <netplay User> <build> <folder or archive>                    a texture pack of one's own
//!     ... -- import <netplay User> <user_data> <file, folder or link>...         what the page's import does with them (bring_in.rs)
//!     ... -- start <netplay User> <user_data>                                   what the launcher does by itself after its start
//!     ... -- remake <user_data> <card> [--disc <dir>]                       Melee's skins an older launcher made (remade.rs)
//!     ... -- folders <netplay User> <build>=<card>...                           what EmissaryRecomp is told (stdout)
//!     ... -- stock <card> <kind> <slot> <out>                                   a costume's own pictures (PNG)
//!     ... -- look <user_data> <card> [--disc <dir>] <mod file>...               a mod checked, not installed (looked.rs)

use futures::future::BoxFuture;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_skins::card_list::BuildCard;
use ppo_skins::library::SkinSource;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The netplay Dolphin's User folder (its card is `Wii/sd.raw`), and no Dolphin.
struct NoDolphin(String);

impl ppo_skins::setup::SkinsDolphin for NoDolphin {
    fn netplay_user_folder(&self) -> String {
        self.0.clone()
    }
    fn launch_skin_preview_dolphin(&self, _: Option<CardOverlay>) -> Arc<dyn RenderDolphin> {
        unreachable!()
    }
    fn launch_skin_thumbs_dolphin(&self, _: CardOverlay, _: u32) -> Arc<dyn RenderDolphin> {
        unreachable!()
    }
    /// (So no thumbnail is made.)
    fn render_busy(&self) -> bool {
        true
    }
    fn custom_textures_on(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { true })
    }
    fn set_custom_textures(&self, _: bool) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let disc = args.iter().position(|a| a == "--disc").map(|i| {
        args.remove(i);
        args.remove(i)
    });
    let of = |i: usize| args.get(i).cloned().ok_or("see the top of try_mods.rs");
    match of(0)?.as_str() {
        "hd" => {
            let user = of(1)?;
            let pack = ppo_skins::hd_textures::hd_pack(&of(2)?).ok_or("no HD textures")?;
            let games = of(3).unwrap_or_else(|_| "https://brawlonline.net/downloads/games/catalog.json".into());
            let at = Instant::now();
            let signal = ppo_dolphin_install::fetch::AbortController::new().signal();
            let run = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            run.block_on(ppo_skins::hd_textures::install_hd_textures(&user, pack, &games, &signal, &mut |_, _| {}))?;
            let (files, bytes) = ppo_skins::texture_packs::measure(Path::new(&ppo_skins::hd_textures::pack_folder(&user, pack)));
            println!("{files} files, {bytes} bytes in {:.1} s", at.elapsed().as_secs_f32());
        }
        "pack" => {
            let at = Instant::now();
            let name = ppo_skins::texture_packs::import(&of(1)?, &of(2)?, &[PathBuf::from(of(3)?)], None, &|_| Ok(()))?;
            println!("{name} in {:.1} s", at.elapsed().as_secs_f32());
        }
        what @ ("import" | "start") => {
            let run = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            let _in = run.enter();
            let mut registry = ppo_ipc::Registry::new();
            let setup = ppo_skins::setup::SkinsSetup {
                dolphin: Arc::new(NoDolphin(of(1)?)),
                user_data: of(2)?,
                builds: Arc::new(Vec::new),
                website: String::new(),
                api: "https://brawlonline.net".into(),
                games: String::new(),
                songs: None,
                stages: None,
            };
            ppo_skins::setup::setup(&mut registry, ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new()), setup);
            if what == "start" {
                let left = || ppo_skins::library::Library::open(Path::new(&args[2])).outdated().len();
                println!("{} another converter made", left());
                run.block_on(tokio::time::sleep(std::time::Duration::from_secs(40)));
                println!("{} left", left());
            }
            for path in &args[3..] {
                let at = Instant::now();
                let call = if path.starts_with("https://") {
                    registry.invoke(ppo_skins::ipc::SKINS_IMPORT_LINK, serde_json::json!({ "url": path, "build": "pplus" }))
                } else {
                    registry.invoke(ppo_skins::ipc::SKINS_LIBRARY_IMPORT, serde_json::json!({ "paths": [path], "build": "pplus" }))
                };
                let call = call.ok_or("no import")?;
                match run.block_on(call) {
                    Ok(v) => {
                        println!("{path}: {} texture packs, refused {}, {:.1} s", v["packs"], v["result"]["refused"], at.elapsed().as_secs_f32());
                        for s in v["result"]["added"].as_array().into_iter().flatten() {
                            println!("  {} (kind {}, slot {}): {}, on {}", s["name"], s["kind"], s["baseSlot"], s["checks"]["verdict"], s["enabled"]);
                        }
                    }
                    Err(e) => println!("{path}: {e}"),
                }
            }
        }
        "remake" => {
            let disc = disc.as_ref().map(|d| ppo_skins::pack::disc_reader(d, None));
            let (mut lib, card) = (ppo_skins::library::Library::open(Path::new(&of(1)?)).with_disc(disc), PathBuf::from(of(2)?));
            println!("{} skins, {} another converter made", lib.all().len(), lib.outdated().len());
            let at = Instant::now();
            let made = lib.make_again(&card);
            println!("{} made again in {:.1} s", made.len(), at.elapsed().as_secs_f32());
            for (was, now) in lib.take_remade(made)? {
                println!("  {:?}: {} -> {}", lib.get(&now).map(|s| &s.name), &was[..12], &now[..12]);
            }
            println!("left: {}", lib.outdated().len());
        }
        "folders" => {
            let builds: Vec<BuildCard> = args[2..]
                .iter()
                .filter_map(|a| a.split_once('='))
                .map(|(id, card)| BuildCard { id: id.into(), name: id.into(), card: card.into(), folder: id.into() })
                .collect();
            print!("{}", ppo_skins::texture_packs::texture_folders(&of(1)?, &builds));
        }
        "stock" => {
            let costume = (of(2)?.parse().map_err(|_| "kind")?, of(3)?.parse().map_err(|_| "slot")?);
            let at = Instant::now();
            let got = ppo_skins::stock_pictures::StockPictures::default().of(Path::new(&of(1)?), &[costume]);
            println!("{} ms", at.elapsed().as_millis());
            for (kind, png) in ["csp", "stc", "bp"].iter().zip(got.values().flatten()) {
                if let Some(png) = png {
                    std::fs::write(Path::new(&of(4)?).join(format!("{kind}.png")), png.as_slice()).map_err(|e| e.to_string())?;
                }
            }
        }
        "look" => {
            let (user_data, card) = (PathBuf::from(of(1)?), PathBuf::from(of(2)?));
            for file in &args[3..] {
                let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
                let size = bytes.len();
                let name = Path::new(file).file_name().unwrap_or_default().to_string_lossy().into_owned();
                let at = Instant::now();
                let read = ppo_mod_pack::archive::read(&bytes, &name, &ppo_skins::pack::wanted, ppo_mod_pack::archive::Limits::default())?;
                let found = ppo_skins::import::find_skins(read.entries.into_iter().map(|e| ppo_skins::import::ArchiveFile { path: e.path, data: e.data }).collect());
                let reader = disc.as_ref().map(|d| ppo_skins::pack::disc_reader(d, None));
                let (lib, result) = ppo_skins::looked::look(&user_data, &name, found, &card, reader, SkinSource::File, &name, None, None)?;
                let kept = ppo_skins::texture_packs::measure(&lib.files()).1;
                println!("{name}: {size} bytes, {} ms, {} costumes ({} refused), {kept} bytes kept", at.elapsed().as_millis(), result.added.len(), result.refused.len());
                for s in &result.added {
                    println!("  {} {:?} {:?} csp {} stc {} bp {}", s.name, s.checks.verdict, s.checks.findings, s.has_csp, s.has_stc, s.has_bp);
                }
                for r in &result.refused {
                    println!("  refused: {r:?}");
                }
            }
        }
        other => return Err(format!("{other}: see the top of try_mods.rs")),
    }
    Ok(())
}
