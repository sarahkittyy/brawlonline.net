//! Writes the SD card overlay a set of skins makes, for trying it in a Dolphin by hand or in the
//! harness (harness/tests/test_skin_library.py):
//!
//!     cargo run -p ppo-skins --example library_overlay -- <sd.raw> <out.overlay> <skin.zip|.pac>...
//!
//! Every skin found goes onto its fighter's first slot as base. Prints each placement and the
//! bone check against the base slot's costume. `--blank-stage` adds Smashville drawing nothing (the
//! thumbnails' stage, thumbnails.rs). `--disc <image or folder> [--dolphin-tool <exe>]`: the Brawl disc, as Play
//! has it (without it a Kirby skin's hats are another costume's where the card leaves them to the disc).

use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_skins::card_overlay::write_play_overlay;
use ppo_skins::costume_check::{compare_bones, read_costume};
use ppo_skins::extra_slots::{
    overlay_files, place, read_fighter, SkinData, SlotRequest, PPLUS_ROOT,
};
use ppo_skins::import::{find_skins, read_zip, ArchiveFile};
use ppo_skins::pack::disc_reader;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let blank = args.iter().any(|a| a == "--blank-stage");
    args.retain(|a| a != "--blank-stage");
    let mut after = |flag: &str| {
        let at = args.iter().position(|a| a == flag).filter(|at| at + 1 < args.len())?;
        args.drain(at..at + 2).nth(1)
    };
    let (disc, tool) = (after("--disc"), after("--dolphin-tool"));
    let disc = disc.map(|d| disc_reader(&d, tool.as_deref()));
    if args.len() < 2 || (args.len() < 3 && !blank) {
        return Err("usage: library_overlay <sd.raw> <out.overlay> <skin.zip|.pac>...".into());
    }
    let started = Instant::now();
    let (card, out) = (Path::new(&args[0]), Path::new(&args[1]));
    let mut found = Vec::new();
    for path in &args[2..] {
        let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let files = if path.to_lowercase().ends_with(".zip") {
            read_zip(&data)?
        } else {
            vec![ArchiveFile {
                path: Path::new(path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                data,
            }]
        };
        found.extend(find_skins(files));
    }
    let vol = Fat32Volume::open(card).map_err(|e| e.to_string())?;
    let mut fighters = BTreeMap::new();
    for f in &found {
        let kind = u32::from(f.fighter.kind);
        fighters
            .entry(kind)
            .or_insert(read_fighter(&vol, PPLUS_ROOT, kind)?);
    }
    let requests: Vec<SlotRequest> = found
        .iter()
        .enumerate()
        .map(|(i, f)| SlotRequest {
            sha256: format!("{i}"),
            kind: u32::from(f.fighter.kind),
            base_slot: 0,
        })
        .collect();
    let placed = place(&fighters, &requests);
    let mut skins = Vec::new();
    for (f, (_, p)) in found.into_iter().zip(placed) {
        let p = p.map_err(|e| format!("{:?}", e))?;
        let stock_path =
            ppo_skins::costume_slots::costume_file_path(PPLUS_ROOT, p.kind, p.base_no).unwrap();
        let bones = match (
            read_costume(&f.pac),
            vol.read_file(&stock_path)
                .ok()
                .and_then(|s| read_costume(&s).ok()),
        ) {
            (Ok(skin), Some(stock)) => {
                let diffs: Vec<String> = skin
                    .bones
                    .iter()
                    .zip(&stock.bones)
                    .filter(|(a, b)| {
                        compare_bones(std::slice::from_ref(*a), std::slice::from_ref(*b))
                            != ppo_skins::costume_check::BoneCheck::Same
                    })
                    .take(4)
                    .map(|(a, b)| {
                        format!(
                            "{}/{:?} {:?} vs {}/{:?} {:?}",
                            a.name, a.parent, a.srt, b.name, b.parent, b.srt
                        )
                    })
                    .collect();
                format!(
                    "{:?} ({} bones, stock {}) {}",
                    compare_bones(&skin.bones, &stock.bones),
                    skin.bones.len(),
                    stock.bones.len(),
                    diffs.join("; ")
                )
            }
            (Err(e), _) => format!("unreadable: {e}"),
            (_, None) => "stock unreadable".into(),
        };
        println!(
            "{} {} -> slot {} file {:02} (base slot {} file {:02}, colour {}); csp {} stc {} bp {}; bones {bones}",
            f.fighter.name,
            f.variant,
            p.slot,
            p.file_no,
            p.base_slot,
            p.base_no,
            p.colour,
            f.csp.is_some(),
            f.stc.is_some(),
            f.bp.is_some()
        );
        skins.push(SkinData {
            placement: p,
            pac: f.pac,
            csp: f.csp,
            stc: f.stc,
            bp: f.bp,
        });
    }
    let mut files = if skins.is_empty() { Vec::new() } else { overlay_files(&vol, PPLUS_ROOT, &fighters, &skins, disc.as_ref())? };
    if blank {
        files.extend(ppo_skins::thumbnails::blank_stage_files(&vol, PPLUS_ROOT)?);
    }
    drop(vol);
    for f in &files {
        println!("  {} ({} bytes)", f.path, f.data.len());
    }
    write_play_overlay(card, &files, &[], out)?;
    println!(
        "overlay {} bytes in {:?}",
        ppo_common::fs_stat::metadata(out).map(|m| m.len()).unwrap_or(0),
        started.elapsed()
    );
    Ok(())
}
