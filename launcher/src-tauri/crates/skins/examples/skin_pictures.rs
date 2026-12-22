//! A skin's pictures file for a match (online::pictures), for harness tests
//! (harness/tests/test_skin_online.py): from PNGs, or with none given a test pattern in every role
//! (a colour per role, easy to tell from the stock pictures in a screenshot).
//!
//!     cargo run -p ppo-skins --example skin_pictures -- <out.brres> [--csp a.png] [--stc b.png] [--bp c.png]

use ppo_skins::extra_slots::Image;
use ppo_skins::online::pictures::{pictures_file, BP_SIZE, CSP_SIZE, STC_SIZE};

fn pattern((w, h): (u32, u32), rgb: [u8; 3]) -> Image {
    let rgba = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let edge = x < 2 || y < 2 || x + 2 >= w || y + 2 >= h;
            if edge {
                [255, 255, 255, 255]
            } else {
                [rgb[0], rgb[1], rgb[2], 255]
            }
        })
        .collect();
    Image { width: w, height: h, rgba }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().ok_or("usage: skin_pictures <out.brres> [--csp a.png] [--stc b.png] [--bp c.png]")?;
    let png = |flag: &str| -> Result<Option<Image>, String> {
        match args.iter().position(|a| a == flag) {
            Some(i) => {
                let path = args.get(i + 1).ok_or(format!("{flag} needs a file"))?;
                let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                ppo_skins::import::decode_png(&bytes).map(Some)
            }
            None => Ok(None),
        }
    };
    let (mut csp, mut stc, mut bp) = (png("--csp")?, png("--stc")?, png("--bp")?);
    if csp.is_none() && stc.is_none() && bp.is_none() {
        csp = Some(pattern(CSP_SIZE, [0, 200, 60]));
        stc = Some(pattern(STC_SIZE, [255, 0, 200]));
        bp = Some(pattern(BP_SIZE, [255, 0, 200]));
    }
    let file = pictures_file(csp.as_ref(), stc.as_ref(), bp.as_ref())?.ok_or("no pictures")?;
    std::fs::write(out, &file).map_err(|e| format!("{out}: {e}"))?;
    println!("{} bytes", file.len());
    Ok(())
}
