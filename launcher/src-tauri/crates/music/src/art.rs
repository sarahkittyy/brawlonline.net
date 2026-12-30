//! The stage select's pictures for the page: a stage's own (`MenSelmapPrevbase.<icon>` in `menu2/sc_selmap.pac`), and
//! on Project+'s kind of it the strips along its top with the L, R and Z layouts.

use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::decode_tex0;
use ppo_brawl_assets::formats::container::find_textures;
use ppo_brawl_assets::png::encode_png;
use std::collections::BTreeMap;
use std::path::Path;

const TEXTURE: &str = "MenSelmapPrevbase.";
/// Its square icon, in a frame on Project+'s kind.
const ICON: &str = "MenSelmapIcon.";
const FRAMED: (usize, usize, usize) = (128, 112, 8);
/// (its ending, x, width) of the strips, 42 pixels high from y 1; the picture itself is below them.
const STRIPS: [(&str, usize, usize); 3] = [("L", 1, 74), ("R", 94, 134), ("Z", 236, 75)];
const STRIP: (usize, usize) = (1, 42);
const BELOW: usize = 47;

fn crop(rgba: &[u8], width: usize, x: usize, y: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out: Vec<u8> = (y..y + h).flat_map(|row| rgba[(row * width + x) * 4..(row * width + x + w) * 4].to_vec()).collect();
    // (Its see-through corners are the menu's, not the page's.)
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    out
}

/// Writes `<icon>.png`, `<icon>_L.png`, ... and `<icon>_icon.png` of the build's stages to `dir`; answers the names written, without ending.
pub fn extract(vol: &Fat32Volume, root: &str, dir: &Path) -> Result<Vec<String>, String> {
    let text = |e: ppo_brawl_assets::js::Error| e.to_string();
    let pac = vol.read_file(&format!("{root}/menu2/sc_selmap.pac")).map_err(text)?;
    ppo_common::fs_stat::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (mut found, mut icons): (BTreeMap<u32, _>, BTreeMap<u32, _>) = Default::default();
    for t in find_textures(&pac).map_err(text)? {
        if let Some(icon) = t.tex.name.strip_prefix(ICON).and_then(|n| n.parse().ok()).filter(|_| t.tex.width > 16) {
            icons.entry(icon).or_insert(t);
        } else if let Some(icon) = t.tex.name.strip_prefix(TEXTURE).and_then(|n| n.parse().ok()).filter(|_| t.tex.width > 4) {
            found.entry(icon).or_insert(t);
        }
    }
    let mut out = Vec::new();
    for (icon, t) in found {
        let Ok(img) = decode_tex0(&t.tex, t.palette.as_ref()) else { continue };
        let (w, h) = (img.width as usize, img.height as usize);
        let mut put = |name: String, x: usize, y: usize, pw: usize, ph: usize| -> Result<(), String> {
            let png = encode_png(pw as _, ph as _, &crop(&img.rgba, w, x, y, pw, ph)).map_err(text)?;
            std::fs::write(dir.join(format!("{name}.png")), png).map_err(|e| e.to_string())?;
            out.push(name);
            Ok(())
        };
        if (w, h) == (312, 112) {
            put(icon.to_string(), 0, BELOW, w, h - BELOW)?;
            for (key, x, pw) in STRIPS {
                put(format!("{icon}_{key}"), x, STRIP.0, pw, STRIP.1)?;
            }
        } else {
            put(icon.to_string(), 0, 0, w, h)?;
        }
    }
    for (icon, t) in icons {
        let Ok(img) = decode_tex0(&t.tex, t.palette.as_ref()) else { continue };
        let (w, h) = (img.width as usize, img.height as usize);
        let edge = if (w, h) == (FRAMED.0, FRAMED.1) { FRAMED.2 } else { 0 };
        let (pw, ph) = (w - 2 * edge, h - 2 * edge);
        let png = encode_png(pw as _, ph as _, &crop(&img.rgba, w, edge, edge, pw, ph)).map_err(text)?;
        let name = format!("{icon}_icon");
        std::fs::write(dir.join(format!("{name}.png")), png).map_err(|e| e.to_string())?;
        out.push(name);
    }
    Ok(out)
}
