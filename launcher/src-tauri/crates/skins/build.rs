//! `MELEE_MADE_BY`: what Melee's costumes are converted and drawn by, as a number of the code that does it. A launcher in
//! which that code is another makes the player's again (src/library/remade.rs), and nobody has to remember to say so.

use std::path::{Path, PathBuf};

const CODE: [&str; 6] = ["src/melee", "src/align.rs", "src/brres_edit.rs", "src/pack.rs", "src/texture_encode.rs", "../costume_render/src"];

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_dir() {
        let mut all: Vec<PathBuf> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()).collect();
        all.sort();
        all.iter().for_each(|p| files(p, out));
    } else if at.file_name().is_some_and(|n| n != "tests.rs") {
        out.push(at.to_owned());
    }
}

fn main() {
    let mut all = Vec::new();
    for code in CODE {
        println!("cargo:rerun-if-changed={code}");
        files(Path::new(code), &mut all);
    }
    // (FNV-1a; git may check lines out with or without a \r.)
    let mut number = 0xCBF2_9CE4_8422_2325_u64;
    for file in all {
        for b in std::fs::read(file).unwrap().into_iter().filter(|b| *b != b'\r') {
            number = (number ^ u64::from(b)).wrapping_mul(0x100_0000_01B3);
        }
    }
    println!("cargo:rustc-env=MELEE_MADE_BY={number:016x}");
}
