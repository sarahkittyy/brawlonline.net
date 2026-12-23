//! The Skins page's downloads from the command line, for tests and to look at a mod:
//!
//!     cargo run -p ppo-skins --example try_mods -- hd <netplay User>            Project+'s HD textures installed
//!     ... -- pack <netplay User> <build> <folder or archive>                    a texture pack of one's own
//!     ... -- skins <netplay User> <user_data> <card> [--disc <dir>] <folder or archive>   the same, its costumes made skins (texture_skins.rs)
//!     ... -- folders <netplay User> <build>=<card>...                           what EmissaryRecomp is told (stdout)
//!     ... -- stock <card> <kind> <slot> <out>                                   a costume's own pictures (PNG)
//!     ... -- look <user_data> <card> [--disc <dir>] <mod file>...               a mod checked, not installed (looked.rs)

use ppo_skins::card_list::BuildCard;
use ppo_skins::library::SkinSource;
use std::path::{Path, PathBuf};
use std::time::Instant;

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
            let at = Instant::now();
            let signal = ppo_dolphin_install::fetch::AbortController::new().signal();
            let run = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            run.block_on(ppo_skins::hd_textures::install_hd_textures(&user, &signal, &mut |_, _| {}))?;
            let (files, bytes) = ppo_skins::texture_packs::measure(Path::new(&ppo_skins::hd_textures::pack_folder(&user)));
            println!("{files} files, {bytes} bytes in {:.1} s", at.elapsed().as_secs_f32());
        }
        "pack" => {
            let at = Instant::now();
            let name = ppo_skins::texture_packs::import(&of(1)?, &of(2)?, Path::new(&of(3)?), &|_| Ok(()))?;
            println!("{name} in {:.1} s", at.elapsed().as_secs_f32());
        }
        "skins" => {
            let (user, user_data, card, from) = (of(1)?, PathBuf::from(of(2)?), PathBuf::from(of(3)?), PathBuf::from(of(4)?));
            let name = ppo_skins::texture_packs::import(&user, "pplus", &from, &|_| Ok(()))?;
            let dir = Path::new(&user).join("Load").join("Textures").join("RSBE01-pplus").join(&name);
            let disc = disc.as_deref().map(|d| ppo_skins::pack::disc_reader(d, None));
            let at = Instant::now();
            let mut lib = ppo_skins::library::Library::open(&user_data).with_disc(disc.clone());
            let added = ppo_skins::texture_skins::add(&mut lib, &dir, &name, &card, disc.as_ref(), &user)?;
            println!("{:.1} s; {}", at.elapsed().as_secs_f32(), if added.left { "a texture pack is left" } else { "no texture is left" });
            for s in &added.result.added {
                println!("{} (kind {:#x}, slot {}): {:?} {:?}, csp {} stc {} bp {}, {}", s.name, s.kind, s.base_slot, s.checks.verdict, s.checks.findings, s.has_csp, s.has_stc, s.has_bp, s.sha256);
            }
            for why in &added.kept {
                println!("kept: {why}");
            }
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
