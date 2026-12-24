//! `<KIND>_BASIS`: a hash of the source files that decide a verdict, so that a build with other checks
//! checks every mod again (main.rs `Kind::basis`). Comments, blank lines and tests don't count.

use std::path::Path;

/// The skins' checks (what decides beside these is a change of `CHECK_RULES`).
const SKINS: [&str; 10] = [
    "../skin_check/src/lib.rs",
    "../mod_pack/src/archive.rs",
    "../skins/src/align.rs",
    "../skins/src/costume_check.rs",
    "../skins/src/costume_slots.rs",
    "../skins/src/fighters.rs",
    "../skins/src/import.rs",
    "../skins/src/pack.rs",
    "../skins/src/stock.rs",
    "../skins/src/stock_costumes.txt",
];

/// The stages' (ppo-stages; what a stage of the game is comes from its card, read by music's card.rs).
const STAGES: [&str; 9] = [
    "../skin_check/src/lib.rs",
    "../mod_pack/src/archive.rs",
    "../stages/src/check.rs",
    "../stages/src/collision.rs",
    "../stages/src/fit.rs",
    "../stages/src/layouts.rs",
    "../stages/src/model.rs",
    "../stages/src/pac.rs",
    "../music/src/card.rs",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=SKINS_BASIS={}", basis(&SKINS));
    println!("cargo:rustc-env=STAGES_BASIS={}", basis(&STAGES));
}

fn basis(files: &[&str]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64; // FNV-1a
    for file in files {
        println!("cargo:rerun-if-changed={file}");
        let text = std::fs::read_to_string(Path::new(file)).unwrap_or_else(|e| panic!("{file}: {e}")).replace('\r', "");
        let code = text.split("\n#[cfg(test)]\n").next().unwrap_or_default();
        for line in code.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
            for b in line.bytes().chain([b'\n']) {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    format!("{hash:016x}")
}
