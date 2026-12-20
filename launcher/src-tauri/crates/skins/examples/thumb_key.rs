//! Keys live-view frames into thumbnails (thumbnails.rs), as the launcher does: each
//! `<frame>.jpg` given becomes `<frame>.png` beside it. Prints each thumbnail's size and time.
//!
//!     cargo run -p ppo-skins --example thumb_key -- <frame.jpg>...

use ppo_skins::import::encode_png;
use ppo_skins::thumbnails::{decode_jpeg, key_frame};
use std::time::Instant;

fn main() -> Result<(), String> {
    for path in std::env::args().skip(1) {
        let t = Instant::now();
        let jpeg = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        let frame = decode_jpeg(&jpeg)?;
        match key_frame(&frame) {
            Some(thumb) => {
                let png = encode_png(&thumb)?;
                let out = path.trim_end_matches(".jpg").to_string() + ".png";
                std::fs::write(&out, &png).map_err(|e| e.to_string())?;
                println!("{out}: {} bytes, {}x{} from {}x{}, {} ms", png.len(), thumb.width, thumb.height, frame.width, frame.height, t.elapsed().as_millis());
            }
            None => println!("{path}: no fighter"),
        }
    }
    Ok(())
}
