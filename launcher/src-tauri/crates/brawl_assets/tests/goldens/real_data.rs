//! The launcher's look from the real game files of this machine, against what the original extracted from them
//! (tests/golden/real_data.ts writes that into a folder; BRAWL_ASSETS_REFERENCE names it). Left out when the
//! variable is not set: the folder holds art of the game and is not committed.

use std::collections::BTreeMap;
use std::path::Path;

use ppo_brawl_assets::extract::{extract_brawl_assets, keep_sd_files, DiscInput, ExtractOptions, KeepSdFilesOptions};

use crate::common::{sha256, TempDir};

fn tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(d: &Path, rel: &str, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let p = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), &p, out);
            } else if p == "manifest.json" {
                // All but the time of the extraction, which is its fourth line.
                let text = std::fs::read_to_string(e.path()).unwrap();
                let lines: Vec<&str> = text.lines().enumerate().filter(|(n, _)| *n != 2).map(|(_, l)| l).collect();
                assert!(text.lines().nth(2).unwrap().starts_with("  \"extractedAt\": \""));
                out.insert(p, lines.join("\n"));
            } else {
                out.insert(p, sha256(&std::fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

#[test]
fn the_real_game_files_give_the_files_the_original_gave() {
    let Ok(reference) = std::env::var("BRAWL_ASSETS_REFERENCE") else {
        eprintln!("skipped: BRAWL_ASSETS_REFERENCE is not set");
        return;
    };
    let reference = Path::new(&reference);
    let env = |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_string());
    let disc = DiscInput::Folder { path: env("BRAWL_DISC_FOLDER", "D:/code/pm_rollback/game/rev1-extract/DATA/files") };
    let sd = env("PPLUS_SD_RAW", "D:/code/pm_rollback/run/template-user/Wii/sd.raw");
    let tmp = TempDir::new("brawl-real-data-");
    let text = |name: &str| tmp.join(name).to_string_lossy().into_owned();
    extract_brawl_assets(ExtractOptions {
        disc: Some(disc.clone()),
        sd_raw_path: Some(sd.clone()),
        cache_dir: text("with-sd"),
        all_costumes: true,
        ..Default::default()
    })
    .unwrap();
    extract_brawl_assets(ExtractOptions { disc: Some(disc.clone()), cache_dir: text("disc-only"), ..Default::default() })
        .unwrap();
    let keep = |disc: Option<DiscInput>, name: &str| {
        keep_sd_files(&KeepSdFilesOptions { disc, sd_raw_path: sd.clone(), dest_dir: text(name), tmp_dir: None }).unwrap()
    };
    keep(Some(disc), "kept");
    keep(None, "kept-no-disc");
    for name in ["with-sd", "disc-only", "kept", "kept-no-disc"] {
        let (got, want) = (tree(&tmp.join(name)), tree(&reference.join(name)));
        assert!(!want.is_empty(), "{name}: the reference has files");
        let differing: Vec<&String> =
            want.keys().chain(got.keys()).filter(|k| got.get(*k) != want.get(*k)).collect();
        assert!(differing.is_empty(), "{name}: {} of {} files differ: {:?}", differing.len(), want.len(), &differing[..differing.len().min(10)]);
        eprintln!("{name}: {} files the same", want.len());
    }
}
