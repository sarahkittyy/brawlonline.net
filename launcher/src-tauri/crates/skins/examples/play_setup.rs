//! What Play starts Project+ with when skins are on, for a harness test (harness/tests/test_skin_online.py):
//! the skins imported into a library in `<user_data>` (checked against `<card>`, and the disc with `--disc`),
//! turned on, then the launcher's own `play_overlay` (extra slots and the online marker files, overlay v2) and
//! `Online/skins.json` in `<online_dir>`.
//!
//!     cargo run -p ppo-skins --example play_setup -- <user_data> <card> <online_dir> [--disc <dir>] <skin>...
//!
//! Prints each skin's verdict and the own slots the game is told about.

use ppo_mod_pack::archive::{read, Limits};
use ppo_skins::import::{find_skins, ArchiveFile};
use ppo_skins::library::{Library, SkinSource};
use ppo_skins::pack::{disc_reader, wanted};
use std::path::{Path, PathBuf};

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let disc = args.iter().position(|a| a == "--disc").map(|i| {
        let d = args.remove(i + 1);
        args.remove(i);
        d
    });
    if args.len() < 4 {
        return Err(
            "usage: play_setup <user_data> <card> <online_dir> [--disc <dir>] <skin>...".into(),
        );
    }
    let (user_data, card, online_dir) = (
        PathBuf::from(&args[0]),
        PathBuf::from(&args[1]),
        PathBuf::from(&args[2]),
    );
    let mut lib =
        Library::open(&user_data).with_disc(disc.as_deref().map(|d| disc_reader(d, None)));
    for skin in &args[3..] {
        let bytes = std::fs::read(skin).map_err(|e| format!("{skin}: {e}"))?;
        let got = read(&bytes, skin, &wanted, Limits::default())?;
        let files = got
            .entries
            .into_iter()
            .map(|e| ArchiveFile {
                path: e.path,
                data: e.data,
            })
            .collect();
        let stem = Path::new(skin)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let result = lib.add(find_skins(files), Some(&card), SkinSource::File, &stem)?;
        for s in &result.added {
            println!(
                "{} {}: {:?} {:?}",
                s.name,
                &s.sha256[..12],
                s.checks.verdict,
                s.checks.findings
            );
            if s.checks.usable() {
                lib.set_enabled(&s.sha256, true)?;
            }
        }
        for r in &result.refused {
            println!("refused: {r:?}");
        }
    }
    let vol =
        ppo_brawl_assets::fat32_writer::Fat32Volume::open(&card).map_err(|e| e.to_string())?;
    println!(
        "card free: {} MB",
        u64::from(vol.free_clusters()) * vol.cluster_size() as u64 / 1_048_576
    );
    drop(vol);
    let overlay = ppo_skins::library_setup::play_overlay(&user_data, &card, false)?;
    println!(
        "overlay: {}",
        overlay.map_or("none".into(), |p| p.display().to_string())
    );
    ppo_skins::sync::online_files::refresh_skins_file(&user_data, &online_dir, true)
        .map_err(|e| e.to_string())?;
    let skins_json =
        std::fs::read_to_string(online_dir.join("skins.json")).map_err(|e| e.to_string())?;
    println!("skins.json: {}", skins_json.replace('\n', " "));
    Ok(())
}
